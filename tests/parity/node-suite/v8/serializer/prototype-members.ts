// The v8 Serializer and Deserializer exports own prototype objects that hold
// the methods the runtime attaches there; the Default* prototypes inherit
// from them. What runs on those members runs.
import v8 from "node:v8";

const S: any = v8.Serializer.prototype;
const D: any = v8.Deserializer.prototype;

function show(label: string, proto: any, keys: string[]): void {
  for (const k of keys) {
    const f = proto[k];
    if (typeof f === "function") console.log(label, k, f.name, f.length);
    else console.log(label, k, "missing");
  }
}

show("serializer", S, [
  "writeHeader", "writeValue", "releaseBuffer", "writeUint32",
  "writeUint64", "writeDouble", "writeRawBytes", "transferArrayBuffer",
]);
show("deserializer", D, [
  "readHeader", "readValue", "readUint32", "readUint64",
  "readDouble", "readRawBytes", "transferArrayBuffer", "getWireFormatVersion",
]);
console.log("constructors", S.constructor === v8.Serializer, D.constructor === v8.Deserializer);
console.log(
  "default parents",
  Object.getPrototypeOf(v8.DefaultSerializer.prototype) === S,
  Object.getPrototypeOf(v8.DefaultDeserializer.prototype) === D,
);
try {
  S.writeHeader.call({});
  console.log("no throw");
} catch (error: any) {
  console.log("brand", error.name);
}
