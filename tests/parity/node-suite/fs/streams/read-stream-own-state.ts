// What a program sees of the properties of a file's read stream, and of the
// options it gave, from its birth to 'close'.
import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const root = fs.mkdtempSync(join(tmpdir(), "read-stream-state-"));
const file = join(root, "file.txt");
fs.writeFileSync(file, "0123456789".repeat(20));

const seen = (rs: any) =>
  [rs.path === file, rs.bytesRead, rs.readableHighWaterMark, rs.readableEncoding, rs.destroyed, rs.closed, rs._eventsCount, Object.keys(rs._events).length].join();

function run(label: string, options: any, act: (rs: any) => void = () => {}) {
  return new Promise<void>((resolve) => {
    const before = JSON.stringify(options);
    const rs: any = fs.createReadStream(file, options);
    console.log(label, "born", seen(rs), rs.readableFlowing);
    let text = "", kind = "";
    rs.on("open", (fd: number) => console.log(label, "open", typeof fd, rs.pending));
    rs.on("data", (c: any) => { kind = typeof c === "string" ? "string" : "bytes"; text += c; });
    rs.on("error", (e: any) => console.log(label, "error", e.code ?? e.message));
    rs.on("end", () => console.log(label, "end", kind, text.length, text.slice(0, 5), rs.bytesRead));
    rs.on("close", () => {
      console.log(label, "close", rs.fd, rs.destroyed, rs.closed, rs.listenerCount("data"), JSON.stringify(options) === before);
      resolve();
    });
    act(rs);
  });
}

async function main() {
  await run("plain", undefined);
  await run("encoding", { encoding: "latin1" });
  await run("string option", "hex");
  await run("range", { start: 3, end: 7, highWaterMark: 2 });
  await run("frozen options", Object.freeze({ start: 1, encoding: "utf8" }));
  await run("getter options", { get highWaterMark() { return 16; } });
  await run("inherited options", Object.create({ start: 195 }));
  await run("destroyed", {}, (rs) => { rs.removeAllListeners("open"); rs.destroy(new Error("cut")); });
  await run("own path", {}, (rs) => { rs.extra = 1; rs.path = file; });

  // Two streams share nothing.
  const [a, b]: any[] = [fs.createReadStream(file), fs.createReadStream(file, { encoding: "utf8" })];
  a.on("x", () => {});
  console.log("two", a._events === b._events, a.listenerCount("x"), b.listenerCount("x"), a.readableEncoding, b.readableEncoding);
  await Promise.all([a, b].map((s) => new Promise((r) => { s.on("close", r); s.destroy(); })));

  // The same with a changed Object.prototype. Perry can refuse the change.
  const base: any = Object.prototype;
  try { base.added = "seen"; } catch (e) { if (!(e instanceof TypeError)) throw e; }
  await run("changed prototype", { encoding: "utf8", start: 5 });
  try { delete base.added; } catch (e) { if (!(e instanceof TypeError)) throw e; }
  await run("restored prototype", { encoding: "utf8", start: 5 });

  await new Promise<void>((resolve) => {
    fs.createReadStream(join(root, "none")).on("error", (e: any) => { console.log("missing", e.code, e.syscall); resolve(); });
  });
  fs.rmSync(root, { recursive: true });
}
main();
