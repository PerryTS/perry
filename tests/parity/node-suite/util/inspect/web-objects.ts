// Blob, File and ReadableStream, whose state is native: names, fields and the
// text past the depth limit.
import { inspect } from "node:util";

const blob = new Blob(["héllo"], { type: "text/plain" });
const file = new File(["abc"], "a b.txt", { type: "text/x", lastModified: 5 });
console.log(blob, new Blob());
console.log(file);
console.log({ blob, list: [file] });
console.log({ a: { b: { blob, c: { blob, file } } } });
console.log(inspect(blob, { depth: 0 }), inspect({ blob }, { depth: 0 }));
class MyFile extends File {}
console.log(new MyFile(["x"], "n", { lastModified: 1 }));

const stream = new ReadableStream();
console.log(stream);
stream.getReader();
console.log(stream);
console.log(new ReadableStream({ type: "bytes" }));
console.log(new ReadableStream({ start(c) { c.close(); } }), new ReadableStream({ start(c) { c.error(1); } }));
console.log({ a: { b: { c: { stream } } } });
console.log(blob.stream());
