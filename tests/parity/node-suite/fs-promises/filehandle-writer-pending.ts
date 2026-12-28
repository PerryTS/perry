// parity-node-argv: --experimental-stream-iter
// A FileHandle writer takes no synchronous call beside a pending one, close()
// waits for it, and a handle opened for reading refuses writev().
import { mkdtemp, open, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
const tag = async (n: string, f: () => any) => { try { let v = f(); const sync = !(v && typeof v.then === "function"); v = await v; console.log(n, sync, typeof v === "object" ? JSON.stringify(v) : v); } catch (e: any) { console.log(n, "ERR", e.code, e.message); } };
const race = (p: any, ms = 60) => Promise.race([p.then(() => "settled", (e: any) => "rejected " + e.code), new Promise((r) => setTimeout(() => r("pending"), ms))]);
(async () => {
  const enc = new TextEncoder(); const dir = await mkdtemp(join(tmpdir(), "perry-writer-")); const P = join(dir, "f");
  { const h: any = await open(P, "w"); const w = h.writer();
    const p = w.write(enc.encode("aaaa"));
    console.log("writeSync pending", w.writeSync(enc.encode("bb"))); console.log("writevSync pending", w.writevSync([enc.encode("c"), enc.encode("d")])); console.log("endSync pending", w.endSync());
    await p; console.log("writeSync after", w.writeSync(enc.encode("ee"))); console.log("writevSync after", w.writevSync([enc.encode("f"), enc.encode("g")]));
    const v = w.writev([enc.encode("h"), enc.encode("i")]); console.log("writeSync beside writev", w.writeSync(enc.encode("X"))); await v;
    const e = w.end(); console.log("writeSync beside end", (() => { try { return w.writeSync(enc.encode("Y")); } catch (x: any) { return x.code; } })(), "endSync", (() => { try { return w.endSync(); } catch (x: any) { return x.code; } })()); console.log("end", await e);
    console.log(await readFile(P, "utf8")); await h.close(); }
  { const h: any = await open(P, "w"); const w = h.writer(); await w.write(enc.encode("one")); const c = h.close(); console.log("close with writer", await race(c)); console.log("fd", h.fd > 0); await tag("write after close", () => w.write(enc.encode("two"))); await tag("end", () => w.end()); console.log("close after end", await race(c)); console.log("fd", h.fd); console.log(await readFile(P, "utf8")); }
  { const h: any = await open(P, "w"); const w = h.writer({ autoClose: true }); await w.write(enc.encode("one")); const c = h.close(); console.log("autoClose close", await race(c)); await tag("end", () => w.end()); console.log("then", await race(c), h.fd); }
  { const h: any = await open(P, "w"); const w = h.writer(); const c = h.close(); console.log("close, fail", await race(c)); w.fail(new Error("x")); console.log("after fail", await race(c)); }
  { const h: any = await open(P, "w"); const w = h.writer(); const c = h.close(); await tag("again writer", () => h.writer()); await tag("stat", () => h.stat().then(() => "ok")); await tag("write", () => h.write("q").then((x: any) => x.bytesWritten)); console.log("close twice", await race(h.close())); console.log("endSync", w.endSync()); console.log("after", await race(c)); }
  await writeFile(P, "0123456789");
  { const h: any = await open(P, "r");
    await tag("writev r", () => h.writev([enc.encode("ab")])); await tag("writev r pos", () => h.writev([enc.encode("ab")], 2)); await tag("writev r empty", () => h.writev([])); await tag("writev r empty buf", () => h.writev([new Uint8Array(0)]));
    await tag("write r", () => h.write("ab")); await tag("write r buf", () => h.write(enc.encode("ab"))); await tag("appendFile r", () => h.appendFile("ab")); await tag("writeFile r", () => h.writeFile("ab")); await tag("truncate r", () => h.truncate(1)); await h.close(); }
  { const h: any = await open(P, "w"); await tag("readv w", () => h.readv([new Uint8Array(2)])); await tag("read w", () => h.read(new Uint8Array(2))); await tag("readFile w", () => h.readFile()); try { await h.close(); } catch {} }
  { const h: any = await open(P, "r"); const w = h.writer(); await tag("writer.write r", () => w.write(enc.encode("a"))); await tag("writer.writeSync r", () => w.writeSync(enc.encode("a"))); await tag("end", () => w.end()); await tag("close", () => h.close()); }
  await rm(dir, { recursive: true });
})();
