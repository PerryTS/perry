import { Readable } from "node:stream";

function printHooks(stream: Readable) {
  const keys = Reflect.ownKeys(stream).filter(k => k === "_read" || k === "_destroy");
  console.log("own", keys.join(","));
  console.log("enumerable", Object.keys(stream).filter(k => k === "_read" || k === "_destroy").join(","));
  for (const key of keys) {
    const d = Object.getOwnPropertyDescriptor(stream, key)!;
    console.log(key, d.value, d.writable, d.enumerable, d.configurable);
  }
}

for (const enumerable of [true, false]) {
  const stream = new Readable();
  Object.defineProperty(stream, "_destroy", { value: 1, writable: true, enumerable: true, configurable: true });
  Object.defineProperty(stream, "_read", { value: 2, writable: enumerable, enumerable, configurable: true });
  printHooks(stream);
  Reflect.deleteProperty(stream, "_destroy");
  Object.defineProperty(stream, "_destroy", { value: 3, configurable: true });
  printHooks(stream);
}
