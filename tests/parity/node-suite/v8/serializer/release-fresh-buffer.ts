import v8 from "node:v8";

// releaseBuffer() hands the bytes over: the next write starts a fresh buffer.
// Object references and transfers reach back over the release.
const s = new v8.Serializer();
const take = (label: string) => {
  const bytes = s.releaseBuffer();
  console.log(label, bytes.length, bytes.toString("hex"));
};
const object = { a: 1 };
s.writeHeader();
s.writeValue(object);
take("first:");
take("again:");
s.writeValue(object);
s.writeValue({ b: 2 });
s.writeUint32(5);
take("after:");
const transferred = new ArrayBuffer(2);
s.transferArrayBuffer(3, transferred);
s.writeValue(transferred);
take("transfer:");
s.writeValue(transferred);
take("transfer again:");
console.log("empty:", new v8.Serializer().releaseBuffer().length);

// The two halves are one stream.
const w = new v8.Serializer();
w.writeHeader();
w.writeValue(object);
const head = w.releaseBuffer();
w.writeValue([object]);
const d = new v8.Deserializer(Buffer.concat([head, w.releaseBuffer()]));
d.readHeader();
const copy = d.readValue();
console.log("one stream:", d.readValue()[0] === copy);

// Many short-lived instances, a few of them kept.
const kept: v8.Serializer[] = [];
for (let i = 0; i < 20000; i++) {
  const each = new v8.Serializer();
  each.writeUint32(i);
  if (i % 5000 === 0) kept.push(each);
  new v8.Deserializer(Buffer.from([1])).readUint32();
}
console.log("kept:", kept.map((each) => each.releaseBuffer().toString("hex")).join(" "));
