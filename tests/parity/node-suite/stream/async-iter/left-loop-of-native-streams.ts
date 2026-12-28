// The streams over files, codecs, children and sockets are aborted too when
// their loop is left.
import { spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PassThrough } from "node:stream";
import zlib from "node:zlib";
const er = (e: any) => (e ? `${e.name}:${e.code}:${e.message}` : String(e));
const wait = (ms = 60) => new Promise((r) => setTimeout(r, ms));
async function leave(name: string, s: any, how: string) {
  const log: string[] = []; s.on("error", (e: any) => log.push("error " + er(e))); s.on("close", () => log.push("close")); s.on("end", () => log.push("end"));
  try { for await (const c of s) { if (how === "break") break; if (how === "throw") throw new Error("mine"); } } catch (e) { log.push("caught " + er(e)); }
  log.push("after"); await wait(); console.log(name, how, log.join(" ; "), s.destroyed, er(s.errored));
}
(async () => {
  const dir = fs.mkdtempSync(join(tmpdir(), "perry-left-")); const file = join(dir, "f"); fs.writeFileSync(file, "x".repeat(200000));
  for (const how of ["break", "throw"]) for (const encoding of [undefined, "utf8"] as const) {
    await leave("file " + encoding, fs.createReadStream(file, encoding), how);
    if (!encoding) await leave("gzip", fs.createReadStream(file).pipe(zlib.createGzip()), how);
    const through = new PassThrough({ encoding }); through.write("a"); await leave("through " + encoding, through, how);
    const child = spawn("sh", ["-c", "echo one; sleep 0.02; echo two"]); if (encoding) child.stdout.setEncoding(encoding); await leave("child " + encoding, child.stdout, how);
  }
  const srv = net.createServer((s) => { s.on("error", () => {}); s.write("hello"); setTimeout(() => s.end("bye"), 20); }); await new Promise<void>((r) => srv.listen(0, () => r()));
  for (const how of ["break", "throw"]) for (const enc of [false, true]) { const c = net.connect((srv.address() as any).port); if (enc) c.setEncoding("utf8"); await leave("net " + enc, c, how); }
  srv.close(); fs.rmSync(dir, { recursive: true });
})();
