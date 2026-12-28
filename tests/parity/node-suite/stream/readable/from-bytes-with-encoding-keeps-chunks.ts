// A Readable.from() byte stream with an encoding gives one chunk per item of its
// source, also when a character is split between two items.
import { Readable } from "node:stream";

const words = ["one\n", "two\n", "thrée\n", "four\n"];
const split = [Buffer.from([0x61, 0xc3]), Buffer.from([0xa9, 0x62]), Buffer.from([0xe2]), Buffer.from([0x82, 0xac])];
const sources: Record<string, () => any> = {
  array: () => [...words],
  "split array": () => [...split],
  set: () => new Set(words),
  "sync generator": () => (function* () { yield* words; })(),
  "split generator": () => (function* () { yield* split; })(),
  "async generator": () => (async function* () { yield* words; })(),
  "failing generator": () => (function* () { yield "one\n"; throw new Error("boom"); })(),
};
for (const highWaterMark of [undefined, 65536]) {
  for (const name of Object.keys(sources)) {
    if (highWaterMark && name === "async generator") continue;
    const make = () => {
      const options = highWaterMark ? { objectMode: false, highWaterMark } : { objectMode: false };
      return Readable.from(sources[name](), options).setEncoding("utf8");
    };
    const seen: string[] = [];
    try {
      for await (const chunk of make()) seen.push(chunk);
    } catch (error: any) {
      seen.push(error.message);
    }
    console.log(name, highWaterMark, "loop", JSON.stringify(seen));

    const read: string[] = [];
    await new Promise<void>((done) => {
      const stream = make();
      stream.on("readable", () => {
        let chunk;
        while ((chunk = stream.read()) !== null) read.push(chunk);
      });
      stream.on("error", (error) => read.push(error.message));
      stream.on("close", done);
    });
    console.log(name, highWaterMark, "readable", JSON.stringify(read));
  }
}

// A default stream is in object mode, and the encoding can come late.
let text = "";
for await (const chunk of Readable.from([...split]).setEncoding("utf8")) text += chunk;
console.log("object mode", text);
for (const objectMode of [true, false]) {
  const late: string[] = [];
  await new Promise<void>((done) => {
    const stream = Readable.from([Buffer.from("zero"), ...split], { objectMode });
    stream.on("data", (chunk) => {
      if (late.push(String(chunk)) === 1) stream.setEncoding("utf8");
    });
    stream.on("end", done);
  });
  console.log("late encoding", objectMode, late.join(""));
}
