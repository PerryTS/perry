// The constructor stays constructable when an instance reads it first.
import * as fs from "node:fs";
import { createWriteStream } from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-fs-ctor-"));
const first = createWriteStream(path.join(dir, "first"));
console.log(typeof Object.getPrototypeOf(first));
const second = new fs.WriteStream(path.join(dir, "second"));
second.end("written", () => {
  console.log(fs.readFileSync(path.join(dir, "second"), "utf8"));
  first.end(() => fs.rmSync(dir, { recursive: true }));
});
