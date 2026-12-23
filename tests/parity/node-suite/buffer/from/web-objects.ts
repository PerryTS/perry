// `Buffer.from` refuses an object that is no text, no bytes and not array-like,
// also a web object such as a Request or a Blob. So do its neighbours.
const objects: Record<string, () => any> = {
  Request: () => new Request("http://localhost/"),
  Response: () => new Response("body"),
  Blob: () => new Blob(["blob"]),
  File: () => new File(["file"], "name"),
  FormData: () => { const form = new FormData(); form.append("a", "b"); return form; },
  Headers: () => new Headers({ a: "b" }),
  URL: () => new URL("http://localhost/"),
  URLSearchParams: () => new URLSearchParams("a=b"),
  ReadableStream: () => new ReadableStream(),
  WritableStream: () => new WritableStream(),
  TransformStream: () => new TransformStream(),
  AbortController: () => new AbortController(),
  AbortSignal: () => AbortSignal.abort(),
  TextEncoder: () => new TextEncoder(),
  TextDecoder: () => new TextDecoder(),
  Event: () => new Event("x"),
  Map: () => new Map(),
  Promise: () => Promise.resolve(1),
  RegExp: () => /x/,
  "plain object": () => ({}),
  null: () => null,
  number: () => 7,
};
const four = Buffer.from([1, 2, 3, 4]);
const uses: Record<string, (x: any) => unknown> = {
  from: (x) => Buffer.from(x),
  "from, encoding": (x) => Buffer.from(x, "utf8"),
  "from valueOf": (x) => Buffer.from({ valueOf: () => x } as any),
  "from an array": (x) => Buffer.from([x, 5]),
  concat: (x) => Buffer.concat([x]),
  byteLength: (x) => Buffer.byteLength(x),
  compare: (x) => Buffer.compare(four, x),
  equals: (x) => four.equals(x),
  write: (x) => Buffer.alloc(4).write(x),
  indexOf: (x) => four.indexOf(x),
  decode: (x) => new TextDecoder().decode(x),
};
for (const [use, f] of Object.entries(uses)) {
  for (const [name, make] of Object.entries(objects)) {
    let line: string;
    try {
      const result = f(make());
      line = Buffer.isBuffer(result) ? "Buffer " + result.toString("hex") : String(result);
    } catch (e: any) {
      line = e.name + " " + e.code + (use === "from" ? " " + e.message : "");
    }
    console.log(use, "|", name, "|", line);
  }
}
// What is accepted stays accepted.
console.log(Buffer.from({ length: 2, 0: 7, 1: 8 } as any), Buffer.from(new String("text") as any), Buffer.from({ [Symbol.toPrimitive]: () => "p" } as any));
console.log(Buffer.from(new Uint8Array([1, 2]).buffer), Buffer.from([1, 2, 3]), Buffer.from("é"));
