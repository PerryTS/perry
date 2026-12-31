// The Writable getters of process.stdout, and of a receiver without a state.
import { Readable, Writable } from "node:stream";

const names = [
  "closed", "destroyed", "writable", "writableEnded", "writableFinished",
  "writableNeedDrain", "writableObjectMode", "writableCorked",
];
const out = process.stdout as any;
console.log(names.map((name) => `${name}=${out[name]}`).join(" "));
function plain(prototype: object, name: string): void {
  const { get } = Object.getOwnPropertyDescriptor(prototype, name)!;
  console.log(name, get!.call({}));
}
for (const name of names) plain(Writable.prototype, name);
for (const name of ["closed", "destroyed", "readable", "readableEnded", "readableObjectMode"]) {
  plain(Readable.prototype, name);
}
