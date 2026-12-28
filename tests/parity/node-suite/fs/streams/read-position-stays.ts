// A read with a position leaves the file where it stands, a stream with `start`
// too.
import fs from "node:fs";
import { open } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
(async () => {
  const dir = fs.mkdtempSync(join(tmpdir(), "perry-position-")); const file = join(dir, "f");
  fs.writeFileSync(file, "0123456789");
  { const h = await open(file, "r"); const s = h.createReadStream({ start: 4, end: 6, autoClose: false }); let b = ""; for await (const x of s) b += x; const x = await h.read(Buffer.alloc(3), 0, 3, null); console.log("pos", b, x.buffer.toString()); await h.close().catch(() => {}); }
  { const fd = fs.openSync(file, "r"); const s = fs.createReadStream("", { fd, start: 4, autoClose: false }); let b = ""; for await (const x of s) b += x; const q = Buffer.alloc(3); console.log("fd pos", b, fs.readSync(fd, q, 0, 3, null), q.toString()); const s2 = fs.createReadStream("", { fd, autoClose: false }); b = ""; for await (const x of s2) b += x; console.log("no start", b); fs.closeSync(fd); }
  { const fd = fs.openSync(file, "r+"); const w = fs.createWriteStream("", { fd, start: 2, autoClose: false }); await new Promise<void>((r) => w.end("ZZ", () => r())); const q = Buffer.alloc(4); fs.readSync(fd, q, 0, 4, null); console.log("w pos", q.toString()); fs.closeSync(fd); }
  { const h: any = await open(file, "r"); await h.read(Buffer.alloc(2), 0, 2, 5); await h.readv([Buffer.alloc(2)], 6); const x = await h.read(Buffer.alloc(3), 0, 3, null); console.log("read pos", x.buffer.toString()); await h.close(); }
  fs.rmSync(dir, { recursive: true });
})();
