// exec, execFile and fs.exists carry their promise form, as Node's do.
import { exec, execFile } from "node:child_process";
import * as childProcess from "node:child_process";
import { exists } from "node:fs";
import * as fs from "node:fs";
import { createRequire } from "node:module";
import { promisify } from "node:util";

const load = createRequire(import.meta.url);
const custom = promisify.custom;
for (const [name, f] of [
  ["exec", exec],
  ["execFile", execFile],
  ["exists", exists],
  ["namespace exec", childProcess.exec],
  ["namespace exists", fs.exists],
  ["required execFile", load("node:child_process").execFile],
  ["required exists", load("node:fs").exists],
] as [string, any][]) {
  const d = Object.getOwnPropertyDescriptor(f, custom);
  console.log(name, typeof d?.value, d?.enumerable, d?.writable, d?.configurable, Object.getOwnPropertySymbols(f).length);
  console.log(name, f[custom]?.name, f[custom]?.length, promisify(f) === f[custom], promisify(promisify(f)) === f[custom]);
}

const show = async (name: string, run: () => any) => {
  try {
    console.log(name, await run());
  } catch (e: any) {
    console.log(name, "rejects", e instanceof Error ? (e as any).code : e);
  }
};
await show("exists", () => promisify(exists)("."));
await show("exists, no such file", () => promisify(fs.exists)("./no such file"));
await show("exists, no argument", () => (promisify(fs.exists) as any)());
await show("exec", () => promisify(exec)("echo hi"));
await show("exec fails", () => promisify(exec)("exit 3"));
await show("execFile", () => promisify(execFile)("echo", ["a", "b"]));
await show("the hook itself", () => (exec as any)[custom]("echo hook"));
await show("by its registered name", () => (exec as any)[Symbol.for("nodejs.util.promisify.custom")]("echo name"));

const order: string[] = [];
const answered = promisify(exists)(".").then(() => order.push("answer"));
order.push("after the call");
await answered;
console.log(order.join());
