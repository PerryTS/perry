// Any object but an array or a function is an options object of `crypto.hash()`.
import crypto from "node:crypto";

const hash: any = crypto.hash;
const withEncoding = (value: any) => Object.assign(value, { outputEncoding: "base64" });
class Options {
  get outputEncoding() {
    return "base64";
  }
}
const objects: Record<string, any> = {
  proxy: new Proxy({ outputEncoding: "base64" }, {}),
  date: withEncoding(new Date(0)),
  map: withEncoding(new Map()),
  set: withEncoding(new Set()),
  error: withEncoding(new Error("x")),
  promise: withEncoding(Promise.resolve(1)),
  regExp: withEncoding(/x/),
  floats: withEncoding(new Float64Array(1)),
  bytes: withEncoding(new Uint8Array(1)),
  buffer: withEncoding(Buffer.alloc(1)),
  view: withEncoding(new DataView(new ArrayBuffer(1))),
  wrapper: withEncoding(new String("hex")),
  instance: new Options(),
  bare: withEncoding(Object.create(null)),
  array: [],
  arrayProxy: new Proxy([], {}),
  function: () => 1,
  class: Options,
};
for (const [name, options] of Object.entries(objects)) {
  try {
    console.log(name, hash("md5", "a", options));
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
}

// An options getter can take the memory of the data away.
const memory = new ArrayBuffer(8);
const detaching = {
  get outputEncoding() {
    structuredClone(memory, { transfer: [memory] });
    return "hex";
  },
};
console.log("detached", hash("md5", Buffer.from(memory), detaching));
