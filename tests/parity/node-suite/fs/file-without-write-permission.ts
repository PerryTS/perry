import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-read-only-"));
const file = path.join(dir, "file");
const code = (run: () => unknown) => {
  try {
    run();
    return "ok";
  } catch (error) {
    return (error as NodeJS.ErrnoException).code;
  }
};
fs.writeFileSync(file, "text");
fs.chmodSync(file, 0o444);
console.log("mode", (fs.statSync(file).mode & 0o222).toString(8));
console.log("access", code(() => fs.accessSync(file, fs.constants.W_OK)), code(() => fs.accessSync(file)));
console.log("write", code(() => fs.writeFileSync(file, "other")), fs.readFileSync(file, "utf8"));
fs.utimesSync(file, 10, 20);
console.log("times", fs.statSync(file).atimeMs, fs.statSync(file).mtimeMs);
fs.chmodSync(file, 0o644);
console.log("write again", code(() => fs.writeFileSync(file, "other")), fs.readFileSync(file, "utf8"));
fs.chmodSync(file, 0o444);
fs.unlinkSync(file);
console.log("exists", fs.existsSync(file));
fs.rmSync(dir, { recursive: true });
