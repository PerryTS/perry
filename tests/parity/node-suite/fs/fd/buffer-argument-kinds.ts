// What fs reads into or writes from: a view, or a string to write; any other
// value throws, and nothing is read or written.
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
const file = path.join(os.tmpdir(), "buffer-kinds-" + process.pid);
fs.writeFileSync(file, "hello");
const kinds: [string, () => any][] = [
  ["buffer", () => Buffer.alloc(8)], ["uint8", () => new Uint8Array(8)], ["float64", () => new Float64Array(2)],
  ["int16 view", () => new Int16Array(new ArrayBuffer(16), 4, 3)], ["data view", () => new DataView(new ArrayBuffer(8))],
  ["array buffer", () => new ArrayBuffer(8)], ["object", () => ({})], ["object with length", () => ({ length: 8 })],
  ["array", () => [1, 2, 3]], ["function", () => () => 1], ["map", () => new Map([[1, 2]])], ["proxy of buffer", () => new Proxy(Buffer.alloc(8), {})],
  ["integer", () => 5], ["fraction", () => 0.1], ["negative", () => -7.3], ["NaN", () => NaN],
  ["short string", () => "abc"], ["string", () => "a longer string"], ["bigint", () => 5n], ["symbol", () => Symbol("s")],
  ["true", () => true], ["null", () => null], ["undefined", () => undefined],
];
const bytes = (v: any): string => ArrayBuffer.isView(v) ? Buffer.from(v.buffer, v.byteOffset, v.byteLength).toString("hex") : v instanceof ArrayBuffer ? Buffer.from(v).toString("hex") : typeof v;
const failed = (e: any) => "throws " + e.name + " " + e.code + " " + e.message.split("\n")[0];
const attempt = (what: string, f: () => any) => { let r: string; try { r = String(f()); } catch (e: any) { r = failed(e); } console.log(what + " | " + r); };
const reads: [string, (fd: number, v: any) => any][] = [
  ["readSync", (fd, v) => fs.readSync(fd, v)],
  ["readSync offset", (fd, v) => fs.readSync(fd, v, 1, 3, 0)],
  ["readSync null offset", (fd, v) => fs.readSync(fd, v, null as any, 3, 0)],
  ["readSync zero length", (fd, v) => fs.readSync(fd, v, 0, 0, 0)],
  ["readSync options", (fd, v) => fs.readSync(fd, v, { length: 3 })],
  ["readvSync", (fd, v) => fs.readvSync(fd, [v])],
  ["readvSync list", (fd, v) => fs.readvSync(fd, v)],
];
const writes: [string, (fd: number, v: any) => any][] = [
  ["writeSync", (fd, v) => fs.writeSync(fd, v)],
  ["writeSync offset", (fd, v) => fs.writeSync(fd, v, 1, 2)],
  ["writeSync options", (fd, v) => fs.writeSync(fd, v, { length: 2 })],
  ["writevSync", (fd, v) => fs.writevSync(fd, [v])],
  ["writevSync list", (fd, v) => fs.writevSync(fd, v)],
];
const main = async () => {
  for (const [kind, make] of kinds) {
    for (const [name, use] of reads) {
      const fd = fs.openSync(file, "r"); const v = make();
      attempt(kind + ", " + name, () => use(fd, v) + " " + bytes(v)); fs.closeSync(fd);
    }
    for (const [name, use] of writes) {
      const out = file + "-out"; const fd = fs.openSync(out, "w"); const v = make();
      attempt(kind + ", " + name, () => use(fd, v)); fs.closeSync(fd);
      console.log("  file " + fs.readFileSync(out, "hex"));
    }
    const call = (name: string, f: (done: (e: any, n?: any) => void) => void) => new Promise<void>((resolve) => {
      const done = (e: any, n?: any) => { console.log(kind + ", " + name + " | " + (e ? "error " + e.code : n)); resolve(); };
      try { f(done); } catch (e: any) { console.log(kind + ", " + name + " | " + failed(e)); resolve(); }
    });
    const fd = fs.openSync(file, "r+"); const v = make();
    await call("read", (done) => fs.read(fd, v, 0, 3, 0, (e, n) => done(e, n + " " + bytes(v))));
    await call("read options", (done) => fs.read(fd, v, { length: 3, position: 0 }, (e: any, n: any) => done(e, n + " " + bytes(v))));
    if (typeof v !== "string") await call("write", (done) => fs.write(fd, v, 0, 0, 0, done as any));
    await call("readv", (done) => fs.readv(fd, [v], 0, done as any));
    await call("writev", (done) => fs.writev(fd, v, 0, done as any));
    fs.closeSync(fd);
    const handle = await fs.promises.open(file, "r+");
    const settle = async (name: string, f: () => Promise<any>) => { try { console.log(kind + ", " + name + " | " + (await f())); } catch (e: any) { console.log(kind + ", " + name + " | rejects " + e.name + " " + e.code); } };
    await settle("handle.read", async () => (await handle.read(v, 0, 3, 0)).bytesRead);
    await settle("handle.read options", async () => (await handle.read({ buffer: v, length: 3, position: 0 })).bytesRead);
    // Node rejects a proxied buffer here with an error that has no code.
    if (kind !== "proxy of buffer") await settle("handle.write", async () => (await handle.write(v, 0, 0, 0)).bytesWritten);
    await settle("handle.readv", async () => (await handle.readv([v], 0)).bytesRead);
    await settle("handle.writev", async () => (await handle.writev(v, 0)).bytesWritten);
    await handle.close();
    fs.writeFileSync(file, "hello");
  }
  fs.unlinkSync(file); fs.unlinkSync(file + "-out");
};
main();
