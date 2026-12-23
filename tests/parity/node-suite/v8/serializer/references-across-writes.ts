import { DefaultDeserializer, DefaultSerializer, deserialize, serialize } from "node:v8";

// An array that grows between two writes, reached by a binding and by a slot
// that was stored before the growth.
const serializer = new DefaultSerializer();
serializer.writeHeader();
const array: number[] = [1];
const holder = { array };
serializer.writeValue(array);
for (let i = 0; i < 100; i++) array.push(i);
serializer.writeValue(array);
serializer.writeValue(holder.array);

const deserializer = new DefaultDeserializer(serializer.releaseBuffer());
deserializer.readHeader();
const first: any = deserializer.readValue();
console.log("first:", first.length, first[0]);
console.log("again:", deserializer.readValue() === first);
console.log("by slot:", deserializer.readValue() === first);

// Containers holding the array under its old head.
const list: any[] = [1];
const graph = { set: new Set<any>([list]), map: new Map<any, any>([[list, list]]), list };
for (let i = 0; i < 100; i++) list.push(graph);
const copy: any = deserialize(serialize(graph));
console.log("set:", copy.set.has(copy.list), "map:", copy.map.get(copy.list) === copy.list);
console.log("list:", copy.list.length, copy.list[100] === copy);

// Same shape through structuredClone.
const clone: any = structuredClone(graph);
console.log("clone:", clone.set.has(clone.list), clone.map.get(clone.list) === clone.list, clone.list[100] === clone);

// Identity across collections: objects written earlier move or die.
const many = new DefaultSerializer();
many.writeHeader();
const kept = { kept: true };
many.writeValue(kept);
let junk: any[] = [];
for (let round = 0; round < 40; round++) {
  many.writeValue({ round });
  junk = [];
  for (let i = 0; i < 20000; i++) junk.push({ i, text: "x" + i });
  many.writeValue(kept);
}
const reader = new DefaultDeserializer(many.releaseBuffer());
reader.readHeader();
const keptCopy: any = reader.readValue();
let good = 0;
for (let round = 0; round < 40; round++) {
  const fresh: any = reader.readValue();
  junk = [];
  for (let i = 0; i < 20000; i++) junk.push({ i });
  if (fresh.round === round && reader.readValue() === keptCopy) good++;
}
console.log("rounds:", good, junk.length);
