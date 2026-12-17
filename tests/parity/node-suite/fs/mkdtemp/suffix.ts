// mkdtemp appends six characters from [A-Za-z0-9] to the prefix, in each of
// its three forms. A longer suffix lengthens every path built under the
// directory; a Unix socket path past sun_path (104 bytes on macOS) then fails
// to listen. The directory is its owner's only, and a failure names the
// template.
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const prefix = path.join(os.tmpdir(), "perry-mkdtemp-suffix-");
const suffix = (dir: string) => {
  const s = dir.slice(prefix.length);
  return `${dir.startsWith(prefix)} ${s.length} ${/^[A-Za-z0-9]+$/.test(s)}`;
};

const sync = fs.mkdtempSync(prefix);
console.log("sync", suffix(sync));
console.log("mode", (fs.statSync(sync).mode & 0o777).toString(8));
fs.rmdirSync(sync);

const seen = new Set<string>();
for (let i = 0; i < 20; i++) {
  const dir = fs.mkdtempSync(prefix);
  seen.add(dir);
  fs.rmdirSync(dir);
}
console.log("distinct", seen.size);

try {
  fs.mkdtempSync("/perry-no-such-directory/a");
} catch (err: any) {
  console.log(err.message, err.path);
}

fs.mkdtemp(prefix, (err, dir) => {
  console.log("callback", err, suffix(dir));
  fs.rmdirSync(dir);
  fs.promises.mkdtemp(prefix).then((dir2) => {
    console.log("promise", suffix(dir2));
    fs.rmdirSync(dir2);
  });
});
