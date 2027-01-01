// `process.env = value` replaces the property: every later read, write and delete
// uses the new value. The first object still names the environment, which is
// what a child process without `options.env` gets.
import { execFileSync } from "node:child_process";
import proc, { env as named } from "node:process";
import * as ns from "node:process";

process.env.BEFORE = "b";
const first = process.env;
const read = () => [process.env.X, process.env["Y"], process.env.BEFORE, typeof process.env.X];
const show = (name: string, ...values: unknown[]) => console.log(name, ...values);
show("before", read());

const fresh: any = { X: 1, Y: { deep: true } };
show("value of the assignment", (process.env = fresh) === fresh);
show("after", read());
show("names", process.env === fresh, first === process.env, proc.env === fresh);
show("imports keep the first object", named === first, ns.env === first);
const key = ["X"].join("");
show("computed", process.env[key], key in process.env, "PATH" in process.env, Object.keys(process.env));

process.env.Z = 5 as any;
show("write", fresh.Z, first.Z);
process.env.Z += 1 as any;
show("compound", process.env.Z);
show("delete", delete process.env.X, fresh.X, process.env.X);
const { Y, Q = "default" } = process.env as any;
show("destructured", Y, Q);

process.env = { ...first, EXTRA: "1" };
show("copy", process.env.EXTRA, process.env.BEFORE, first.EXTRA, process.env?.EXTRA?.length);
const windows = process.platform === "win32";
const child = (options: object) =>
  execFileSync(windows ? "cmd" : "sh", windows ? ["/c", "echo [%EXTRA%]"] : ["-c", 'echo "[${EXTRA-%EXTRA%}]"'], {
    encoding: "utf8",
    timeout: 10_000,
    ...options,
  }).trim();
show("child", child({}), child({ env: { ...first, EXTRA: "own" } }), child({ env: first }));

(process as any)["env"] = { W: "computed store" };
show("store", process.env.W);
const alias: any = process;
alias.env = { W: "alias" };
show("store", process.env.W, alias.env.W);
globalThis.process.env = { W: "globalThis" };
show("store", process.env.W, globalThis.process.env.W);
Object.defineProperty(process, "env", {
  value: { W: "defined" },
  configurable: true,
  enumerable: true,
  writable: true,
});
show("store", process.env.W);
Reflect.set(process, "env", { W: "Reflect" });
show("store", process.env.W);

process.env = {
  get W() {
    return "getter";
  },
} as any;
show("accessor", process.env.W);

// A method of the new value is called on it.
process.env = {
  F(...rest: number[]) {
    return [this === process.env, rest.length];
  },
  N: 3,
} as any;
const f = ["F"].join("");
const env: any = process.env;
show("this", (process.env.F as any)(1), process.env.F?.(), process.env?.F(), process.env["F"](...[1, 2]));
show("this", process.env[f](), process.env[f]?.(), env.F(), process.env.F``);
show("number", process.env.N + 1, (process.env.N as any) === 3);

let failure = "";
(process as any).env = undefined;
try {
  process.env.W;
} catch (error: any) {
  failure = `${error.name}: ${error.message}`;
}
process.env = first;
process.env.BACK = 7 as any;
show("undefined", failure);
show("method of the first object", process.env.toString(), process.env.hasOwnProperty("BACK"));
// Node's console reads process.env: nothing prints while it is gone.
const deleted = [delete (process as any).env, typeof process.env, "env" in process];
process.env = first;
const direct = [delete process.env, typeof process.env, "env" in process];
process.env = first;
show("deleted", deleted, direct);
show("first again", process.env.BACK, first.BACK, process.env.BEFORE);
