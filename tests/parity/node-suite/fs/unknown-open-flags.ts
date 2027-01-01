// A flag that `open` does not know is refused before the call returns, and by
// rejection from the promise functions.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-unknown-flags-"));
const file = path.join(dir, "f");
fs.writeFileSync(file, "hi");
const F: any = fs, P: any = fs.promises;
const show = (label: string, e: any) => console.log(label, e.name, e.code, e.message);
const sync = (label: string, f: () => unknown) => { try { f(); console.log(label, "ok"); } catch (e) { show(label, e); } };
const never = () => console.log("the callback ran");
for (const flag of ["zz", "RW", "r ", {}, true] as any[]) {
  const l = typeof flag + " " + String(flag);
  const options = { flag };
  for (const name of ["writeFileSync", "appendFileSync"]) sync(`${l} ${name}`, () => F[name](file, "x", options));
  sync(`${l} openSync`, () => F.openSync(file, flag));
  sync(`${l} open`, () => F.open(file, flag, never));
  for (const name of ["writeFile", "appendFile"]) sync(`${l} ${name}`, () => F[name](file, "x", options, never));
  sync(`${l} readFile`, () => F.readFile(file, options, never));
  for (const [name, call] of [
    ["writeFile", () => P.writeFile(file, "x", options)], ["appendFile", () => P.appendFile(file, "x", options)],
    ["readFile", () => P.readFile(file, options)], ["open", () => P.open(file, flag)],
  ] as [string, () => Promise<unknown>][]) {
    try { await call(); console.log(l, "promises", name, "ok"); } catch (e) { show(`${l} promises ${name}`, e); }
  }
}
sync("empty openSync", () => F.openSync(file, ""));
sync("fraction openSync", () => F.openSync(file, 1.5));
for (const flag of [undefined, null, "r", "rs", "sr+", "as"] as any[]) sync(`${flag} openSync`, () => fs.closeSync(F.openSync(file, flag)));
console.log(fs.readFileSync(file, "utf8"));
await new Promise<void>((resolve) => fs.writeFile(file, "new", { flag: "" } as any, (e) => { console.log(e, fs.readFileSync(file, "utf8")); resolve(); }));
fs.rmSync(dir, { recursive: true, force: true });
