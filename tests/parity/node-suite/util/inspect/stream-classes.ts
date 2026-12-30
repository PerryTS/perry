// Readers, writers and the transforms of another class print their own name.
import { inspect } from "node:util";

const reader = new ReadableStream().getReader();
reader.read();
console.log(reader, inspect(reader, { depth: 0 }), inspect({ a: { b: { c: reader } } }));
const byob = new ReadableStream({ type: "bytes" }).getReader({ mode: "byob" });
console.log(byob);
byob.read(new Uint8Array(4));
console.log(byob);

const writer = new WritableStream().getWriter();
console.log(writer, inspect(writer, { depth: 0 }));
await writer.close();
console.log(writer);
writer.releaseLock();
try {
  console.log(inspect(writer));
} catch (error) {
  console.log((error as Error).message);
}

const gzip = new CompressionStream("gzip");
console.log(gzip, inspect(gzip, { depth: 0 }), inspect(gzip, { customInspect: false }));
console.log(new DecompressionStream("gzip"), { nested: new TextEncoderStream() });
console.log(new TextDecoderStream("utf-8", { fatal: true }), new TransformStream());

const empty = new Response("").body!;
console.log(empty, new Response("text").body, new Response(""));
await empty.getReader().read();
console.log(empty);
console.log(new ReadableStream({ type: "bytes", start: (c) => c.close() }));

// The fields are read before the hook of the first one runs.
const hooked: any = new ReadableStream();
const released = hooked.getReader();
released.read().catch(() => {});
hooked[inspect.custom] = () => (released.releaseLock(), "changed");
const shown = inspect(released);
console.log(shown.includes("stream: changed"), shown.includes("readRequests: 1"));

// A getter in place of a field does not run.
for (const stream of [
  new CompressionStream("gzip"), new DecompressionStream("gzip"),
  new TextEncoderStream(), new TextDecoderStream(),
]) {
  let reads = 0;
  for (const key of ["readable", "encoding"]) {
    Object.defineProperty(stream, key, { get() { reads++; throw new Error("read"); } });
  }
  console.log(inspect(stream).startsWith(stream.constructor.name), reads);
}
