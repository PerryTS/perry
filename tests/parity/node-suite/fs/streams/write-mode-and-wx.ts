// createWriteStream honours `mode` with `flags`, and a `wx` open error
// rejects pipeline() rather than escaping it.
// createWriteStream 同時遵守 mode 與 flags；wx 的開檔錯誤會讓 pipeline() 拒絕。
import * as fs from "node:fs";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_write_mode_wx-"));
process.umask(0o022);

const a = ROOT + "/a.bin";
await pipeline(Readable.from([Buffer.from("secret")]), fs.createWriteStream(a, { mode: 0o600, flags: "wx" }));
console.log("a mode:", (fs.statSync(a).mode & 0o777).toString(8), fs.readFileSync(a, "utf8"));

const b = ROOT + "/b.bin";
await new Promise<void>((resolve) => {
  const ws = fs.createWriteStream(b, { mode: 0o640 });
  ws.end("x", () => resolve());
});
console.log("b mode:", (fs.statSync(b).mode & 0o777).toString(8));

try {
  await pipeline(Readable.from([Buffer.from("again")]), fs.createWriteStream(a, { flags: "wx", mode: 0o600 }));
  console.log("wx resolved");
} catch (e: any) {
  console.log("wx rejected:", e.code, e.syscall);
}
console.log("a kept:", fs.readFileSync(a, "utf8"));

const src = ROOT + "/src.txt";
fs.writeFileSync(src, "y");
try {
  await pipeline(fs.createReadStream(src), fs.createWriteStream(a, { flags: "wx" }));
  console.log("wx fs source resolved");
} catch (e: any) {
  console.log("wx fs source rejected:", e.code);
}

for (const mode of [-1, 384.5]) {
  const bad = ROOT + "/bad.bin";
  await new Promise<void>((resolve) => {
    fs.createWriteStream(bad, { flags: "wx", mode }).on("error", (e: any) => {
      console.log("bad mode", mode, e.name, e.code, e.message, fs.existsSync(bad));
      resolve();
    });
  });
}

const lc = fs.createWriteStream(ROOT + "/lc.bin");
const f = () => {};
const g = () => {};
lc.on("error", f);
lc.on("error", f);
lc.on("error", g);
console.log("listenerCount:", lc.listenerCount("error"), lc.listenerCount("error", f), lc.listenerCount("error", () => {}));
lc.off("error", f);
console.log("after off:", lc.listenerCount("error"), lc.listenerCount("error", f));
await new Promise<void>((resolve) => lc.end(resolve));
fs.rmSync(ROOT, { recursive: true, force: true });
