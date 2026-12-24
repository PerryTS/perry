// An fs error's own properties (errno, code, syscall, path, dest) serialize in
// every JSON.stringify mode, as Node's do.
import * as fs from "fs";

function show(label: string, e: any) {
  console.log(label, "keys", Object.keys(e).join(","));
  console.log(label, "top", JSON.stringify(e));
  console.log(label, "element", JSON.stringify([e]));
  console.log(label, "nested", JSON.stringify({ err: e }));
  console.log(label, "list", JSON.stringify(e, ["code", "path", "syscall"]));
  console.log(label, "list element", JSON.stringify([e], ["code"]));
  console.log(label, "indent", JSON.stringify(e, null, 2));
  console.log(label, "replacer", JSON.stringify(e, (k, v) => (k === "errno" ? undefined : v)));
  console.log(label, "entries", JSON.stringify(Object.entries(e)));
  console.log(label, "spread", JSON.stringify({ ...e }));
}

try {
  fs.readFileSync("/nonexistent-perry-dir/missing.txt");
} catch (e) {
  show("readFileSync", e);
}
try {
  fs.statSync("/nonexistent-perry-dir/missing.txt");
} catch (e) {
  show("statSync", e);
}
try {
  fs.renameSync("/nonexistent-perry-dir/a", "/nonexistent-perry-dir/b");
} catch (e) {
  show("renameSync", e);
}
fs.promises.readFile("/nonexistent-perry-dir/missing.txt").catch((e) => show("promises", e));
