// Blob, File, FormData and the web streams, whose state is native: names, fields and the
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

const form = new FormData();
console.log(form);
form.append("a", "1");
form.append("b", "2");
form.append("a", "3");
form.append("7", file);
console.log(form, { a: { b: { form } } });
console.log(inspect(form, { depth: 0 }));

const writable = new WritableStream();
console.log(writable, { a: { b: { writable } } });
await writable.getWriter().close();
console.log(writable);
const transform = new TransformStream();
console.log(transform, { a: { b: { transform } } });
console.log(inspect(transform, { depth: 1 }), inspect(transform, { depth: 0 }));

class MyForm extends FormData {}
class MyWritable extends WritableStream {}
class MyTransform extends TransformStream {}
class MyReadable extends ReadableStream {}
console.log(new MyForm(), new MyWritable(), new MyReadable());
console.log(new MyTransform());

// A field named __proto__, here and in an ordinary object.
const proto = new FormData();
proto.append("__proto__", "x");
console.log(proto, JSON.parse('{"__proto__":1,"b":2}'));
