import { PassThrough, Readable } from "node:stream";
import { StringDecoder } from "node:string_decoder";

// setEncoding() with a chunk cut at every byte: the chunks are the ones a
// StringDecoder gives, with what it still holds at the end.
const encodings = ["utf8", "utf16le", "ucs2", "base64", "base64url", "hex", "latin1"] as const;
const inputs = {
  utf8: Buffer.from("a😀€b"),
  utf16: Buffer.from("a😀b", "utf16le"),
  "utf16 lone surrogates": Buffer.from([0x3d, 0xd8, 0x3d, 0xd8, 0x41, 0x00, 0x00, 0xde]),
  "utf16 cut": Buffer.from([0x41, 0x00, 0x3d, 0xd8, 0x00]),
  "utf8 cut": Buffer.from([0xe2, 0x82, 0x41, 0xf0, 0x9f]),
};
const cuts = (bytes: Buffer) => [
  ...Array.from(bytes, (_, at) => [bytes.subarray(0, at), bytes.subarray(at)].filter((part) => part.length)),
  Array.from(bytes, (byte) => Buffer.from([byte])),
];
async function read(stream: Readable, encoding: BufferEncoding, feed: () => void) {
  const out: string[] = [];
  stream.setEncoding(encoding);
  stream.on("data", (chunk) => out.push(chunk));
  const end = new Promise((resolve) => stream.on("end", resolve));
  feed();
  await end;
  return out;
}

for (const encoding of encodings) {
  for (const [name, bytes] of Object.entries(inputs)) {
    let same = 0;
    let line = "";
    const all = cuts(bytes);
    for (const chunks of all) {
      const decoder = new StringDecoder(encoding);
      const want = [...chunks.map((chunk) => decoder.write(chunk)), decoder.end()].filter(Boolean);
      const readable = new Readable({ read() {} });
      const pushed = await read(readable, encoding, () => {
        for (const chunk of chunks) readable.push(chunk);
        readable.push(null);
      });
      const through = new PassThrough();
      const written = await read(through, encoding, () => {
        for (const chunk of chunks) through.write(chunk);
        through.end();
      });
      line = JSON.stringify(pushed);
      if (line === JSON.stringify(want) && line === JSON.stringify(written)) same++;
    }
    console.log(encoding, name, same === all.length, line);
  }

  // Bytes that were buffered before the encoding was set.
  const late = new Readable({ read() {} });
  for (const byte of inputs.utf16) late.push(Buffer.from([byte]));
  late.setEncoding(encoding);
  late.push(null);
  let text = "";
  for await (const chunk of late) text += chunk;
  console.log(encoding, "late", JSON.stringify(text));
}
