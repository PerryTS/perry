import fs from "node:fs";
import os from "node:os";
import path from "node:path";

// Without `**` a pattern names its depth, so a glob reads no directory below
// it, and a link to a parent is no endless path.
const started = Date.now();
console.log(fs.globSync("/et*").length > 0, fs.globSync("/et*/host*").length > 0);
const root = fs.mkdtempSync(path.join(os.tmpdir(), "glob-"));
for (const dir of ["a/b/c", "a/x", "z", ".h"]) fs.mkdirSync(path.join(root, dir), { recursive: true });
for (const file of ["1.txt", "a/2.txt", "a/b/3.txt", "a/b/c/4.txt", "a/x/5.js", "z/6.js", ".h/7.js"]) {
  fs.writeFileSync(path.join(root, file), "");
}
fs.symlinkSync("..", path.join(root, "a/up"));
fs.symlinkSync("nowhere", path.join(root, "broken"));
const show = (pattern: string | string[], options: any = {}) =>
  console.log(JSON.stringify(pattern), JSON.stringify(fs.globSync(pattern, { cwd: root, ...options }).sort()));
for (const pattern of [
  "*", "**", "*.txt", "a/*", "a/*/*", "**/*.txt", "a/up/*.txt", "a/up/a/up/*.txt", "**/up/*",
  "{a,z}/*.js", "a/../*.txt", "*/", "broken", "brok*", "none/*", ".h/*", "a/b/../*.txt", "",
]) show(pattern);
show(["*.txt", "a/*.txt"]);
show("**/*.txt", { exclude: ["a/b"] });
show("**/*", { exclude: ["a/**"] });
show("**/*", { exclude: (name: string) => name === "a" });
fs.glob("a/*", { cwd: root }, async (error, found) => {
  console.log(error, JSON.stringify((found as string[]).sort()));
  const all: string[] = [];
  for await (const entry of fs.promises.glob("**/*.txt", { cwd: root })) all.push(entry);
  console.log(JSON.stringify(all.sort()));
  let top = 0;
  for await (const _ of fs.promises.glob("/et*")) top++;
  console.log(top > 0, Date.now() - started < 5000);
  fs.rmSync(root, { recursive: true });
});
