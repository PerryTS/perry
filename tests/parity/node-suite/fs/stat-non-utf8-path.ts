// A Buffer path whose bytes are not UTF-8 names the file with exactly these bytes.
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "stat-bytes-"));
const name = Buffer.concat([Buffer.from(dir + path.sep), Buffer.from([0x66, 0xff, 0x2e, 0x74])]);
const link = Buffer.concat([Buffer.from(dir + path.sep), Buffer.from([0x6c, 0xfe])]);
let made = false;
try {
  fs.writeFileSync(name, "bytes");
  fs.symlinkSync(name, link);
  made = true;
} catch {
  // Some file systems take UTF-8 names only.
  console.log("no such names here");
}
if (made) {
  console.log("stat", fs.statSync(name).size, fs.statSync(name).isFile());
  console.log("stat bigint", fs.statSync(name, { bigint: true }).size);
  console.log("stat link", fs.statSync(link).size, fs.statSync(link).isSymbolicLink());
  console.log("lstat link", fs.lstatSync(link).isSymbolicLink());
  fs.stat(name, (err, stats) => {
    console.log("callback", err, stats.size);
    fs.promises.lstat(link).then((it) => {
      console.log("promise", it.isSymbolicLink());
      fs.rmSync(dir, { recursive: true });
    });
  });
} else {
  fs.rmSync(dir, { recursive: true });
}
