// opendir({ recursive: true }) gives the entries of every level.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "opendir-recursive-")));
const plain = (text: unknown) => String(text).replaceAll(root, "ROOT").replaceAll("\\", "/");
fs.mkdirSync(path.join(root, "a", "b", "c"), { recursive: true });
for (const file of ["top", "a/one", "a/b/two", "a/b/c/three"]) fs.writeFileSync(path.join(root, file), "");

const shown = (entry: fs.Dirent) =>
  plain(path.join(entry.parentPath, entry.name)) + (entry.isDirectory() ? "/" : "");

const dir = fs.opendirSync(root, { recursive: true });
const names: string[] = [];
for (let entry = dir.readSync(); entry; entry = dir.readSync()) names.push(shown(entry));
dir.closeSync();
console.log("sync", names.sort());

for (const recursive of [true, false]) {
  const found: string[] = [];
  for await (const entry of await fs.promises.opendir(root, { recursive })) found.push(shown(entry));
  console.log("promise", recursive, found.sort());
}

fs.rmSync(root, { recursive: true });
