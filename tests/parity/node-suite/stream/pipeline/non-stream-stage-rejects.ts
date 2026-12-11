// A later pipeline stage that is not a stream, function, iterable or promise
// is refused with ERR_INVALID_ARG_TYPE instead of waiting forever.
// 不是串流的管線階段以 ERR_INVALID_ARG_TYPE 拒絕，而不是永遠等待。
import { Readable, PassThrough, pipeline as pipelineCb } from "node:stream";
import { pipeline } from "node:stream/promises";

for (const [label, stage] of [["object", { update() {} }], ["number", 42]] as const) {
  try {
    await pipeline(Readable.from(["x"]), stage as any, new PassThrough());
    console.log(label, "resolved");
  } catch (e: any) {
    console.log(label, "rejected", e.name, e.code);
    console.log(e.message);
  }
  try {
    pipelineCb(Readable.from(["x"]), stage as any, new PassThrough(), (err) => {
      console.log(label, "callback", err && err.code);
    });
    console.log(label, "callback form returned");
  } catch (e: any) {
    console.log(label, "callback form threw", e.code);
  }
}
