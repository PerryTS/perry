// What a recursive mkdir returns: the first directory it made.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "mkdir-result-")));
const plain = (text: unknown) => String(text).replaceAll(root, "ROOT").replaceAll("\\", "/");
const made = (at: string) => plain(fs.mkdirSync(at, { recursive: true }));
console.log(made(path.join(root, "a", "b", "c")));
console.log(made(path.join(root, "a", "b", "d", "e")));
console.log(made(path.join(root, "a")));
console.log(made(root + "/s/t/"));
process.chdir(root);
console.log(made("relative/below"));
process.chdir(os.tmpdir());
fs.mkdir(path.join(root, "k", "l"), { recursive: true }, (e, first) => {
  console.log(e, plain(first));
  fs.promises.mkdir(path.join(root, "m", "n"), { recursive: true }).then((path) => {
    console.log(plain(path));
    fs.rmSync(root, { recursive: true });
  });
});
