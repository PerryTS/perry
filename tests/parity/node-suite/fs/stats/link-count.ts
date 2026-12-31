// nlink counts the names of a file, by path and by descriptor.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const root = fs.mkdtempSync(path.join(os.tmpdir(), "link-count-"));
const file = path.join(root, "file");
fs.writeFileSync(file, "abc");

async function counts() {
  const fd = fs.openSync(file, "r");
  console.log(
    fs.statSync(file).nlink,
    fs.lstatSync(file).nlink,
    fs.statSync(file, { bigint: true }).nlink,
    fs.fstatSync(fd).nlink,
    (await fs.promises.stat(file)).nlink,
  );
  fs.closeSync(fd);
}
await counts();
fs.linkSync(file, path.join(root, "second"));
fs.linkSync(file, path.join(root, "third"));
await counts();
fs.unlinkSync(path.join(root, "second"));
await counts();

fs.rmSync(root, { recursive: true });
