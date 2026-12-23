import * as crypto from "node:crypto";

// A string written to a cipher stream is read in the encoding of the write,
// whatever stream options the object was created with.
const key = Buffer.alloc(32, 1);
const nonce = Buffer.alloc(12, 2);
const block = Buffer.alloc(16, 2);
const makers: [string, (options?: any) => any][] = [
  ["cbc", (options) => crypto.createCipheriv("aes-256-cbc", key, block, options)],
  ["gcm", (options) => crypto.createCipheriv("aes-256-gcm", key, nonce, options)],
  ["chacha", (options) => crypto.createCipheriv("chacha20-poly1305" as any, key, nonce, options)],
];
const output = (stream: any, writes: [any, any?][]): Promise<string> =>
  new Promise((resolve) => {
    const chunks: Buffer[] = [];
    stream.on("data", (chunk: any) => chunks.push(Buffer.from(chunk)));
    stream.on("end", () => resolve(Buffer.concat(chunks).toString("hex")));
    stream.on("error", (error: any) => resolve(`error ${error.code} ${error.message}`));
    try {
      for (const [chunk, encoding] of writes) stream.write(chunk, encoding);
      stream.end();
    } catch (error: any) {
      resolve(`throws ${error.name} ${error.code} ${error.message}`);
    }
  });

for (const [name, create] of makers) {
  for (const decodeStrings of [true, false]) {
    for (const encoding of ["hex", "base64", "latin1", "utf16le", "buffer", "nope", undefined] as any[]) {
      const writes: [any, any?][] = [["6b6\u00e9", encoding], ["61", encoding]];
      console.log(name, decodeStrings, encoding, await output(create({ decodeStrings }), writes));
    }
  }
  for (const options of [
    { defaultEncoding: "hex", decodeStrings: false },
    { highWaterMark: 0 },
    { highWaterMark: 1 },
    { objectMode: true },
    { objectMode: true, defaultEncoding: "hex" },
  ]) {
    console.log(name, JSON.stringify(options), await output(create(options), [["6b65"], ["6b65", "hex"]]));
  }
}

const encrypted = crypto.createCipheriv("aes-256-cbc", key, block).update("a".repeat(32));
for (const options of [undefined, { decodeStrings: false }] as any[]) {
  const decipher = crypto.createDecipheriv("aes-256-cbc", key, block, options);
  decipher.setAutoPadding(false);
  console.log("decipher", await output(decipher, [[encrypted.toString("base64"), "base64"]]));
}

// Without a `data` listener each `read()` makes room for the next chunk.
const paused: any = crypto.createCipheriv("aes-256-gcm", key, nonce, { highWaterMark: 0 } as any);
paused.write("ab");
paused.write("c");
paused.end();
const parts: Buffer[] = [];
paused.on("readable", () => {
  for (let part = paused.read(); part !== null; part = paused.read()) parts.push(part);
});
paused.on("end", () => console.log("paused", Buffer.concat(parts).toString("hex")));
