// Every kind of store on process.env, first and repeated, reaches the
// environment: the value that process.env gives and the one of a child process.
import { execFileSync } from "node:child_process";
const windows = process.platform === "win32";
function child(name: string): string {
  try {
    const out = windows
      ? execFileSync("cmd", ["/d", "/c", "echo", `%${name}%`])
      : execFileSync("printenv", [name], { stdio: ["ignore", "pipe", "ignore"] });
    const text = out.toString().trim();
    return text === `%${name}%` ? "(unset)" : text;
  } catch {
    return "(unset)";
  }
}
const env: any = process.env;
const show = (label: string, k: string) =>
  console.log(label, JSON.stringify(env[k]), JSON.stringify(process.env[k]), child(k), k in env, Object.keys(process.env).includes(k));
function put(o: any, k: string, v: any) { o[k] = v; }
function named(o: any, v: any) { o.EXO_NAMED = v; }
const keys = ["EXO_A", "EXO_B", "EXO_C", "EXO_D", "EXO_E", "EXO_F", "EXO_G", "EXO_H"];

put(env, keys[0], "1"); put(env, keys[0], "2"); show("keyed twice", keys[0]);
put(env, keys[0], 3); show("keyed number", keys[0]);
named(env, "1"); named(env, "2"); named(env, "3"); show("named thrice", "EXO_NAMED");
put({ EXO_NAMED: 0 }, "EXO_NAMED", 1); named({ EXO_NAMED: 0 }, 1); named(env, "4"); show("named after plain", "EXO_NAMED");
Object.keys(env); // the mirror is filled
put(env, keys[0], "4"); named(env, "5"); show("after keys, keyed", keys[0]); show("after keys, named", "EXO_NAMED");
env[keys[1]] = "5"; env[keys[1]]++; show("keyed ++", keys[1]);
env[keys[1]]--; env[keys[1]]--; show("keyed --", keys[1]);
env.EXO_NAMED++; show("named ++", "EXO_NAMED");
env[keys[2]] = "a"; env[keys[2]] = env[keys[2]] + "b"; env[keys[2]] = env[keys[2]] + "c"; show("append", keys[2]);
delete env[keys[2]]; show("deleted", keys[2]);
put(env, keys[2], "again"); show("added again", keys[2]);
put(env, keys[2], "again2"); show("and again", keys[2]);
delete env.EXO_NAMED; named(env, "n1"); named(env, "n2"); show("named again", "EXO_NAMED");
Object.assign(env, { EXO_D: "1" }); Object.assign(env, { EXO_D: "2", EXO_A: "as" }); show("assign", keys[3]); show("assign", keys[0]);
console.log(Reflect.set(env, keys[4], "1"), Reflect.set(env, keys[4], "2"), Reflect.set(env, keys[4], "3")); show("Reflect.set", keys[4]);
Object.defineProperty(env, keys[5], { value: "d1", writable: true, enumerable: true, configurable: true }); show("define", keys[5]);
Object.defineProperty(env, keys[5], { value: "d2", writable: true, enumerable: true, configurable: true }); show("define again", keys[5]);
Reflect.defineProperty(env, keys[5], { value: "d3", writable: true, enumerable: true, configurable: true }); show("Reflect.define", keys[5]);
({ a: env[keys[6]], b: env.EXO_NAMED } = { a: "p1", b: "q1" } as any);
({ a: env[keys[6]], b: env.EXO_NAMED } = { a: "p2", b: "q2" } as any); show("pattern", keys[6]); show("pattern", "EXO_NAMED");
for (env[keys[7]] of ["x", "y", "z"]); show("for of", keys[7]);
for (env.EXO_NAMED of ["x", "y"]); show("for of named", "EXO_NAMED");
const copy = { ...env }; copy[keys[0]] = "copy"; show("spread copy", keys[0]); console.log(copy[keys[4]]);
const table: Record<string, string> = { EXO_A: "t1", EXO_B: "t2" };
for (let i = 0; i < 3; i++) for (const k in table) env[k] = table[k] + i;
show("loop", keys[0]); show("loop", keys[1]);
put(env, "EXO_INT", 1); put(env, "EXO_INT", 2.5); show("double", "EXO_INT");
put(env, "7", "seven"); put(env, "7", "eight"); show("index key", "7");
console.log(delete env["7"], "7" in env);
put(env, 7 as any, "a"); show("number key", "7"); put(env, 7 as any, "b"); show("number key again", "7");
delete env[7 as any];

// A definition: the environment has values and no attributes.
const attempt = (label: string, f: () => unknown) => {
  try { console.log(label, f()); } catch (e: any) { console.log(label, e.name, e.code, e.message); }
};
const define = (d: PropertyDescriptor) => () => {
  Object.defineProperty(env, keys[0], d);
  return JSON.stringify([env[keys[0]], Object.getOwnPropertyDescriptor(env, keys[0])]);
};
attempt("define partial", define({ value: "a" }));
attempt("define read-only", define({ value: "b", writable: false, enumerable: true, configurable: true }));
attempt("define no value", define({ writable: true, enumerable: true, configurable: true }));
attempt("define getter", define({ get() { return 1; }, enumerable: true, configurable: true }));
attempt("define number", define({ value: 5, writable: true, enumerable: true, configurable: true }));
attempt("define object", define({ value: { toString() { return "obj"; } }, writable: true, enumerable: true, configurable: true }));
attempt("defineProperties", () => {
  Object.defineProperties(env, { EXO_B: { value: "2", writable: true, enumerable: true, configurable: true } });
  return child(keys[1]);
});

// An object that inherits from it, and a Proxy of it.
const heir: any = Object.create(env);
put(heir, keys[0], "own"); put(heir, keys[0], "own2");
console.log("heir", heir[keys[0]], env[keys[0]], Object.keys(heir).join());
const trap: any = new Proxy(env, { set(t: any, k, v) { t[k] = v; return true; } });
put(trap, keys[0], "p1"); put(trap, keys[0], "p2"); show("proxy with a trap", keys[0]);
const bare: any = new Proxy(env, {});
attempt("proxy", () => { put(bare, keys[0], "p3"); return bare[keys[0]]; });
for (const k of [...keys, "EXO_NAMED", "EXO_INT"]) delete env[k];
console.log(keys.some((k) => k in process.env), child(keys[0]));
// A refused freeze changes no later store.
try { Object.freeze(env); } catch {}
for (const v of ["f1", "f2"]) {
  try { put(env, keys[0], v); } catch {}
  console.log("after freeze", child(keys[0]));
}
