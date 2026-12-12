import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-open-mode-"));
const mode = (p: string) => (fs.statSync(p).mode & 0o777).toString(8);
const at = (name: string) => path.join(dir, name);
process.umask(0o022);

fs.closeSync(fs.openSync(at("a"), "wx", 0o600));
console.log("openSync wx 0o600", mode(at("a")));
fs.closeSync(fs.openSync(at("b"), "w", 0o777));
console.log("openSync w 0o777 under umask 022", mode(at("b")));
fs.closeSync(fs.openSync(at("c"), "w", "640"));
console.log("openSync octal string", mode(at("c")));
fs.closeSync(fs.openSync(at("d"), "w"));
console.log("openSync default", mode(at("d")));
fs.closeSync(fs.openSync(at("a"), "w", 0o777));
console.log("existing file keeps its mode", mode(at("a")));

fs.mkdirSync(at("m1"), 0o777);
console.log("mkdirSync 0o777 under umask 022", mode(at("m1")));
fs.mkdirSync(at("m2"), { mode: 0o700 });
console.log("mkdirSync 0o700", mode(at("m2")));
fs.mkdirSync(path.join(at("p"), "q"), { recursive: true, mode: 0o700 });
console.log("recursive parents and leaf", mode(at("p")), mode(path.join(at("p"), "q")));
fs.mkdirSync(at("m1"), { recursive: true, mode: 0o700 });
console.log("recursive on an existing dir keeps its mode", mode(at("m1")));

fs.open(at("cb"), "w", 0o600, (err, fd) => {
  console.log("fs.open callback", err, mode(at("cb")));
  fs.closeSync(fd);
  fs.promises
    .open(at("pr"), "wx", 0o600)
    .then(async (handle) => {
      console.log("fs.promises.open", mode(at("pr")));
      await handle.close();
      await fs.promises.mkdir(at("pm"), { mode: 0o750 });
      console.log("fs.promises.mkdir", mode(at("pm")));
    })
    .finally(() => fs.rmSync(dir, { recursive: true }));
});
