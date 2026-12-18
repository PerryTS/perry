import { DatabaseSync } from "node:sqlite";
const d = Object.getOwnPropertyDescriptor(DatabaseSync, "prototype")!;
console.log(d.value === DatabaseSync.prototype, d.writable, d.enumerable, d.configurable);
console.log(d.value.constructor === DatabaseSync, typeof d.get, typeof d.set);
