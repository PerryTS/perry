import * as crypto from "node:crypto";

// A string written to a Hash or Hmac stream is digested as the bytes its
// encoding names, whatever stream options the object was created with.
const make: [string, (options?: any) => any][] = [
  ["hash", (options) => crypto.createHash("sha256", options)],
  ["hmac", (options) => crypto.createHmac("sha256", "key", options)],
];
const digest = (stream: any, writes: [any, any?][]): Promise<string> =>
  new Promise((resolve) => {
    stream.on("data", (chunk: any) => resolve(chunk.toString("hex")));
    stream.on("error", (error: any) => resolve(`error ${error.code}`));
    try {
      for (const [chunk, encoding] of writes) stream.write(chunk, encoding);
      stream.end();
    } catch (error: any) {
      resolve(`throws ${error.name} ${error.code} ${error.message}`);
    }
  });

for (const [name, create] of make) {
  for (const decodeStrings of [true, false]) {
    for (const encoding of [
      "hex", "HEX", "base64", "base64url", "latin1", "ascii", "utf16le", "utf8",
      "buffer", "BUFFER", "nope", "", null, undefined, 5, {},
    ] as any[]) {
      const writes: [any, any?][] = [["6b6\u00e9", encoding], ["61", encoding]];
      console.log(name, decodeStrings, JSON.stringify(encoding), await digest(create({ decodeStrings }), writes));
    }
    const lone = await digest(create({ decodeStrings }), [["a\ud800b"]]);
    console.log(name, decodeStrings, "lone surrogate", lone);
    const bytes = await digest(create({ decodeStrings }), [[Buffer.from("hi"), "buffer"]]);
    console.log(name, decodeStrings, "bytes", bytes);
    const corked = create({ decodeStrings });
    corked.cork();
    const pending = digest(corked, [["6b", "hex"], ["\u00e9", "latin1"], ["6b65"]]);
    corked.uncork();
    console.log(name, decodeStrings, "corked", await pending);
  }

  const call = (_chunk: any, _encoding: any, done: any) => done();
  const options: [string, any][] = [
    ["defaultEncoding", { defaultEncoding: "hex" }],
    ["defaultEncoding, strings kept", { defaultEncoding: "hex", decodeStrings: false }],
    ["encoding", { encoding: "utf8" }],
    ["highWaterMark 0", { highWaterMark: 0 }],
    ["highWaterMark 1", { highWaterMark: 1 }],
    ["objectMode", { objectMode: true }],
    ["objectMode, defaultEncoding", { objectMode: true, defaultEncoding: "hex" }],
    ["writableObjectMode", { writableObjectMode: true }],
    ["readableObjectMode", { readableObjectMode: true }],
    ["transform", { transform: call }],
    ["flush", { flush: (done: any) => done(null, "flushed") }],
    ["final", { final: (done: any) => done() }],
    ["construct", { construct: (done: any) => done() }],
    ["autoDestroy", { autoDestroy: false }],
    ["emitClose", { emitClose: false }],
  ];
  for (const [label, option] of options) {
    console.log(name, label, await digest(create(option), [["6b65"], ["6b65", "hex"], ["", "hex"]]));
  }
  for (const encoding of ["nope", "buffer", 5] as any[]) {
    console.log(name, "objectMode", encoding, await digest(create({ objectMode: true }), [["6b65", encoding]]));
  }
}
