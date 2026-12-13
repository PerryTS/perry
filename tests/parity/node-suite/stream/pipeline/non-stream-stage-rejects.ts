// A later pipeline stage that is not a stream, function, iterable or promise
// is refused with ERR_INVALID_ARG_TYPE instead of waiting forever.
// 不是串流的管線階段以 ERR_INVALID_ARG_TYPE 拒絕，而不是永遠等待。
import { Readable, PassThrough, pipeline as pipelineCb } from "node:stream";
import { pipeline } from "node:stream/promises";

const stages: [string, unknown][] = [
  ["object", { update() {} }],
  ["number", 42],
  ["symbol", Symbol("s")],
  ["non-callable on", { on: 1 }],
];
for (const [label, stage] of stages) {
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

// An object whose only surface is Symbol.iterator is still a valid stage.
const out: string[] = [];
await pipeline(
  Readable.from(["a"]),
  { *[Symbol.iterator]() { yield "x"; } } as any,
  async (src: any) => { for await (const c of src) out.push(String(c)); },
);
console.log("iterable stage", out.join(","));
