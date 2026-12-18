import { Serializer, Deserializer } from "node:v8";
const s = new Serializer();
const error = Object.getOwnPropertyDescriptor(Serializer.prototype, "_getDataCloneError")!;
console.log(error.value === Error, error.value.length, error.writable, error.enumerable, error.configurable);
console.log((s as any)._getDataCloneError("clone").message);
const d = new Deserializer(Buffer.from([4, 5, 6, 7]));
const raw = Object.getOwnPropertyDescriptor(Deserializer.prototype, "_readRawBytes")!;
console.log(raw.value.length, raw.writable, raw.enumerable, raw.configurable);
console.log(raw.value.call(d, 1), d.readRawBytes(1)[0], (d as any)._readRawBytes(0));
for (const n of [-1, 3, 2, 0, 1]) {
  try { console.log((d as any)._readRawBytes(n)); }
  catch (e: any) { console.log(e.name, e.message); }
}
try { raw.value.call({}, 1); } catch (e: any) { console.log(e.name, e.message); }
