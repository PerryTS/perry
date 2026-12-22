import { PassThrough, Transform, Writable } from "node:stream";
import { createHash, createHmac } from "node:crypto";
// A write after destroy() never reaches _write: the callback gets
// ERR_STREAM_DESTROYED on the next tick and write() returns false (#17241).
function probe(name: string, s: any): void {
  s.on("error", (e: any) => console.log(name, "error", e.code));
  s.destroy();
  const ret = s.write("x", (e: any) => console.log(name, "cb", e?.code, e?.message));
  console.log(name, "ret", ret, "len", s.writableLength);
}
probe("passthrough", new PassThrough());
probe("writable", new Writable({ write(_c, _e, cb) { console.log("_write ran"); cb(); } }));
probe("transform", new Transform({ transform(c, _e, cb) { cb(null, c); } }));
probe("hash", createHash("sha256"));
probe("hmac", createHmac("sha256", "k"));
const q = new PassThrough();
q.destroy();
q.write("b", "utf8", (e: any) => console.log("encoding-arg cb", e?.code));
console.log("sync end");
