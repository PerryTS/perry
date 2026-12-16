// A Transform's readable side is never `sync` outside `_read`, so the
// push(null) from `end()` emits 'readable' before `end()` returns (node's
// onEofChunk -> emitReadable_); a 'readable' queued for the chunk still
// follows on the next tick. A write whose `_transform` fails synchronously
// returns false.
import { PassThrough, Transform, Writable } from "node:stream";

const t = new Transform({
  transform(_chunk, _enc, cb) { cb(); },
  flush(cb) { this.push(Buffer.from("x")); cb(); },
});
t.on("readable", () => console.log("transform readable:", t.read()));
t.end("abc");
console.log("transform end returned");

const p = new PassThrough();
p.on("readable", () => console.log("passthrough readable:", p.read()));
p.end("abc");
console.log("passthrough end returned");

await new Promise<void>((resolve) => setImmediate(resolve));

const failing = new Transform({
  transform(_chunk, _enc, cb) { cb(new Error("bad chunk")); },
});
failing.on("error", (error) => console.log("transform error:", error.message, failing.destroyed));
console.log("failing transform write:", failing.write("x"));

const sink = new Writable({ write(_chunk, _enc, cb) { cb(new Error("bad write")); } });
sink.on("error", (error) => console.log("writable error:", error.message));
console.log("failing writable write:", sink.write("x"));
