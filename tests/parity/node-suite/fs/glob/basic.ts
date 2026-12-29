(process as any).emitWarning = () => {};
import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_glob-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
fs.mkdirSync(ROOT + "/a/b", { recursive: true });
fs.writeFileSync(ROOT + "/root.txt", "root");
fs.writeFileSync(ROOT + "/a/one.txt", "one");
fs.writeFileSync(ROOT + "/a/b/two.txt", "two");
fs.writeFileSync(ROOT + "/a/b/skip.md", "skip");

if (typeof fs.globSync === "function") {
  const matches = fs.globSync(ROOT + "/**/*.txt").sort();
  console.log("globSync count:", matches.length);
  console.log("globSync suffixes:", matches.map((p) => p.slice(ROOT.length + 1)).join(","));
}
if (typeof fs.glob === "function") {
  fs.glob(ROOT + "/**/*.txt", (err, matches) => {
    console.log("glob callback err:", err === null);
    console.log("glob callback count:", matches.sort().length);
  });
}
