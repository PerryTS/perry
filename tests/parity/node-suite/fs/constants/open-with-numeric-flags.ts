// The names and numbers of fs.constants are those of the system, and open reads them.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

console.log(JSON.stringify(fs.constants));

const { O_APPEND, O_CREAT, O_EXCL, O_RDWR, O_TRUNC, O_WRONLY } = fs.constants;
const root = fs.mkdtempSync(path.join(os.tmpdir(), "numeric-flags-"));
const file = path.join(root, "file");
function write(name: string, flags: number, text: string) {
  try {
    const fd = fs.openSync(file, flags);
    fs.writeSync(fd, text);
    fs.closeSync(fd);
    console.log(name, fs.readFileSync(file, "utf8"));
  } catch (e: any) {
    console.log(name, e.code);
  }
}
write("missing", O_RDWR, "x");
write("create", O_WRONLY | O_CREAT, "abcdef");
write("exclusive", O_WRONLY | O_CREAT | O_EXCL, "x");
write("append", O_WRONLY | O_APPEND, "gh");
write("over", O_RDWR, "XY");
write("truncate", O_WRONLY | O_CREAT | O_TRUNC, "z");

fs.rmSync(root, { recursive: true });
