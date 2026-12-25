// Each function checks the kind of its command before it starts a process, in
// a direct call and in a call by name.
import * as cp from "node:child_process";
import { exec, execFile, execFileSync, execSync, fork, spawn, spawnSync } from "node:child_process";

const kinds: [string, any][] = [
  ["undefined", undefined],
  ["null", null],
  ["true", true],
  ["integer", 5],
  ["1e300", 1e300],
  ["bigint", 5n],
  ["object", {}],
  ["array", ["x"]],
  ["function", () => 1],
  ["date", new Date(0)],
  ["array buffer", new ArrayBuffer(8)],
];
const show = (name: string, f: () => any) => {
  try {
    f();
    console.log(name, "started");
  } catch (e: any) {
    console.log(name, e.name, e.code, e.message);
  }
};
const byName: any = cp;
const names = ["fork", "spawn", "spawnSync", "exec", "execSync", "execFile", "execFileSync"];
for (const [kind, value] of kinds) {
  show(`fork ${kind}`, () => fork(value));
  show(`spawn ${kind}`, () => spawn(value));
  show(`spawnSync ${kind}`, () => spawnSync(value));
  show(`exec ${kind}`, () => exec(value));
  show(`execSync ${kind}`, () => execSync(value));
  show(`execFile ${kind}`, () => execFile(value));
  show(`execFileSync ${kind}`, () => execFileSync(value));
  for (const name of names) show(`${name} by name, ${kind}`, () => byName[name](value));
}
for (const name of ["fork", "spawn"]) {
  for (const value of [true, 5, "text", Symbol("s")] as any[]) {
    show(`${name} args ${typeof value}`, () => byName[name]("no-such-file.js", value));
    show(`${name} options ${typeof value}`, () => byName[name]("no-such-file.js", [], value));
  }
}
