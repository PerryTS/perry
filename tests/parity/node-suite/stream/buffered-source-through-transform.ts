// A source that already holds all of its data goes through a transform to a
// function stage: every byte arrives, and the transform is flushed once.
import { createCipheriv } from "node:crypto";
import { PassThrough, Readable, Transform } from "node:stream";
import { pipeline } from "node:stream/promises";

const key = Buffer.alloc(16);
const hex = async (source: AsyncIterable<any>) => {
  const chunks: Buffer[] = [];
  for await (const chunk of source) chunks.push(chunk);
  return Buffer.concat(chunks).toString("hex");
};
const flushing = (options = {}) =>
  new Transform({
    transform(chunk, _encoding, callback) {
      callback(null, chunk);
    },
    flush(callback) {
      console.log("flush");
      this.push("Z");
      callback();
    },
    ...options,
  });
const attempt = async (label: string, source: Readable, stage: Transform) => {
  try {
    console.log(label, await pipeline(source, stage, hex));
  } catch (error: any) {
    console.log(label, "rejected", error.code);
  }
};
const ended = () => {
  const source = new PassThrough();
  source.end("abcdef");
  return source;
};
const pushed = () => {
  const source = new Readable({ read() {} });
  source.push("abcdef");
  source.push(null);
  return source;
};

for (const [name, source] of [["ended", ended], ["pushed", pushed]] as const) {
  await attempt(`${name} cipher`, source(), createCipheriv("aes-128-cbc", key, key) as any);
  await attempt(`${name} transform`, source(), flushing());
}

// A repeated end() does not flush again, with and without a pending final.
const later = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
for (const options of [{}, { final: (done: () => void) => setTimeout(done, 1) }]) {
  const stage = flushing(options);
  let text = "";
  stage.on("data", (chunk) => (text += chunk));
  stage.on("finish", () => console.log("finish"));
  stage.end("abc");
  stage.end();
  await later(20);
  stage.end();
  await later(5);
  console.log("ended twice", text);
}
