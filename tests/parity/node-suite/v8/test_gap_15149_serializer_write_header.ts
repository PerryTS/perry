// #15149: v8.Serializer#writeHeader writes the header instead of throwing
// "not supported", and a class-based write/read round trip matches Node.
import v8 from "node:v8";
const s = new v8.Serializer();
s.writeHeader();
console.log("header bytes", s.releaseBuffer().length);
const w = new v8.Serializer();
w.writeHeader();
w.writeValue({ a: 1, list: [1, "two", null], nested: { ok: true } });
const buf = w.releaseBuffer();
console.log("same as v8.serialize", buf.equals(v8.serialize({ a: 1, list: [1, "two", null], nested: { ok: true } })));
const d = new v8.Deserializer(buf);
d.readHeader();
console.log(JSON.stringify(d.readValue()));
