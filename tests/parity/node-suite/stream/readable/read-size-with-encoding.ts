// read(n) of a byte stream with an encoding counts UTF-16 units of the text: it
// joins and splits chunks, gives null while fewer are there, and the rest at the end.
import { PassThrough, Readable } from "node:stream";

const text = "añ€😀béz😀😀fin";
const cut = (size: number) => {
  const bytes = Buffer.from(text);
  return Array.from({ length: Math.ceil(bytes.length / size) }, (_, i) => bytes.subarray(i * size, (i + 1) * size));
};
const show = (chunk: any) => (typeof chunk === "string" ? JSON.stringify(chunk) : String(chunk && chunk.toString("hex")));
const sources: Record<string, (encoding: any) => Readable> = {
  array: (encoding) => Readable.from(cut(3), { objectMode: false, encoding }),
  generator: (encoding) => Readable.from((function* () { yield* cut(3); })(), { objectMode: false }).setEncoding(encoding),
  "async generator": (encoding) => Readable.from((async function* () { yield* cut(3); })(), { objectMode: false }).setEncoding(encoding),
  pushed: (encoding) => {
    const stream = new Readable({ encoding, read() {} });
    for (const chunk of cut(3)) stream.push(chunk);
    stream.push(null);
    return stream;
  },
  "late encoding": (encoding) => {
    const stream = new Readable({ read() {} });
    for (const chunk of cut(3)) stream.push(chunk);
    stream.setEncoding(encoding);
    stream.push("x");
    stream.push(null);
    return stream;
  },
  transform: (encoding) => {
    const stream = new PassThrough({ encoding });
    for (const chunk of cut(3)) stream.write(chunk);
    stream.end();
    return stream;
  },
};
for (const name of Object.keys(sources)) {
  for (const encoding of ["utf8", "hex", "base64", "latin1", "utf16le"]) {
    for (const size of [1, 3, 4, 100]) {
      const seen: string[] = [];
      await new Promise<void>((done) => {
        const stream = sources[name](encoding);
        stream.on("readable", () => {
          let chunk;
          while ((chunk = stream.read(size)) !== null) seen.push(show(chunk) + "/" + stream.readableLength);
        });
        stream.on("end", done);
      });
      console.log(name, encoding, size, seen.join(" "));
    }
  }
}

const few = new Readable({ encoding: "utf8", read() {} });
few.push("ab€");
console.log("few", show(few.read(4)), few.readableLength, show(few.read(2)), few.readableLength);
few.push("d");
few.unshift("Zé");
console.log("unshift", few.readableLength, show(few.read(3)), few.readableLength);
few.push(null);
console.log("rest", show(few.read(9)), few.readableLength, show(few.read(1)));

const limit = new Readable({ highWaterMark: 5, read() {} }).setEncoding("hex");
console.log("limit", limit.push("ab"), limit.push("c"), limit.readableLength, limit.push("d"));
console.log("raised", show(limit.read(40)), limit.readableHighWaterMark, limit.readableLength);

const middle = new Readable({ read() {} });
for (const chunk of cut(2)) middle.push(chunk);
middle.push(null);
console.log("bytes first", show(middle.read(2)), middle.readableLength);
middle.setEncoding("utf8");
console.log("then text", middle.readableLength, show(middle.read(2)), show(middle.read(5)), show(middle.read()));

const flow = new Readable({ read() {} });
for (const chunk of [Buffer.from("zz"), ...cut(5)]) flow.push(chunk);
flow.push(null);
let flowed = "";
await new Promise<void>((done) => {
  flow.on("data", (chunk) => {
    if (flowed === "") flow.setEncoding("utf8");
    flowed += chunk;
  });
  flow.on("end", done);
});
console.log("flow", flowed);

const many = new Readable({ encoding: "utf8", highWaterMark: 1e6, read() {} });
let want = "";
for (let i = 0; i < 100; i++) {
  many.push(i + ",");
  want += i + ",";
}
console.log("many chunks", many.read(150) === want.slice(0, 150), many.readableLength, many.read() === want.slice(150));

const long = "0123456789é😀".repeat(5000);
for (const size of [7, 1000, 20001]) {
  const stream = new Readable({ encoding: "utf8", read() {} });
  stream.push("head");
  stream.push(long);
  stream.push(null);
  let chunk, joined = "", right = true;
  while ((chunk = stream.read(size)) !== null) {
    joined += chunk;
    right &&= stream.readableLength === 4 + long.length - joined.length && (chunk.length === size || stream.readableLength === 0);
  }
  console.log("long chunk", size, right, joined === "head" + long);
}
