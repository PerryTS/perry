// matchesGlob reached through a dynamic receiver validates both operands like
// Node's validateString: the second operand is named "pattern", and the message
// carries the "Received ..." suffix.
import * as path from "node:path";

const keys = ["win32", "posix"];
const base: any = path;

const calls: Array<[string, () => boolean]> = [
  ["base null path", () => base.matchesGlob(null, "*")],
  ["base null pattern", () => base.matchesGlob("a", null)],
];
for (const k of keys) {
  const ns = (path as any)[k];
  calls.push([`${k} number path`, () => ns.matchesGlob(5, "*")]);
  calls.push([`${k} array pattern`, () => ns.matchesGlob("a", ["*"])]);
  calls.push([`${k} missing pattern`, () => ns.matchesGlob("a")]);
  calls.push([`${k} strings still match`, () => ns.matchesGlob("a.ts", "*.ts")]);
}

for (const [label, call] of calls) {
  try {
    console.log(label, call());
  } catch (e: any) {
    console.log(label, e instanceof TypeError, e.code, e.message);
  }
}
