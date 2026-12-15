// path.matchesGlob validates both operands like Node's validateString:
// a non-string path (checked first) or pattern throws ERR_INVALID_ARG_TYPE.
import * as path from "node:path";

const calls: Array<[string, () => boolean]> = [
  ["null path, empty pattern", () => path.matchesGlob(null as any, "")],
  ["empty path, null pattern", () => path.matchesGlob("", null as any)],
  ["undefined path", () => path.matchesGlob(undefined as any, "*")],
  ["both non-string", () => path.matchesGlob(1 as any, {} as any)],
  ["win32 number path", () => path.win32.matchesGlob(5 as any, "*")],
  ["win32 array pattern", () => path.win32.matchesGlob("a", ["*"] as any)],
  ["posix boolean path", () => path.posix.matchesGlob(true as any, "*")],
  ["strings still match", () => path.matchesGlob("a.ts", "*.ts")],
];

for (const [label, call] of calls) {
  try {
    console.log(label, call());
  } catch (e: any) {
    console.log(label, e instanceof TypeError, e.code, e.message);
  }
}
