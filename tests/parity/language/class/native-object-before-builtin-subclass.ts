// A native object made first does not become the parent of a class that
// extends another native class, nor an instance of it.
import * as fs from "node:fs";
import { stat } from "node:fs/promises";
import { Socket } from "node:net";
import { Readable, Stream } from "node:stream";
import { MIMEType } from "node:util";
import { WASI } from "node:wasi";
import { locks } from "node:worker_threads";

process.removeAllListeners("warning");

const chain = (o: any): string => {
  const names: string[] = [];
  for (let p = Object.getPrototypeOf(o); p; p = Object.getPrototypeOf(p)) names.push(p.constructor.name);
  return names.join(" > ");
};

const stats = fs.statSync("/");
const big = fs.statSync("/", { bigint: true });
await stat("/");
console.log("stats", stats.isDirectory(), stats.mtime instanceof Date, big.isDirectory(), big.mtime instanceof Date);

class Source extends Readable {
  _read() {
    this.push("data");
    this.push(null);
  }
}
const source: any = new Source();
console.log("Readable", typeof source.resume, typeof source.on, typeof source.pipe, source.closed);
console.log(source instanceof Readable, source instanceof Stream, chain(source));
for await (const chunk of source) console.log("chunk", String(chunk));

class Old extends Stream {}
const old: any = new Old();
console.log("Stream", typeof old.pipe, typeof old.on, old instanceof Stream, chain(old));

for (const s of [stats, big] as any[]) {
  console.log("not a stream", s instanceof Stream, s instanceof Readable, typeof s.on, typeof s.resume);
}

const lock: any = await locks.request("a", (held: any) => held);
class Host extends WASI {}
const host: any = new Host({ version: "unstable" });
console.log("WASI", typeof host.start, typeof host.initialize, host instanceof WASI, chain(host));
console.log("lock", lock.name, lock.mode, lock instanceof WASI);
console.log("import", (host.getImportObject().wasi_unstable as any) instanceof Socket);

const mime: any = new MIMEType("text/plain;a=b");
console.log("mime", mime.essence, mime.params.get("a"), mime instanceof Crypto, mime.params instanceof SubtleCrypto);
console.log("crypto", crypto instanceof Crypto, crypto.subtle instanceof SubtleCrypto);
