// A named native class keeps its meaning under the name of a global
// constructor, and `new globalThis.Date()` still makes a Date.
import { Assert as Map, AssertionError as Date, AssertionError as TypeError } from "node:assert";
import { Worker } from "node:cluster";
import { Server as RegExp } from "node:http";
import { Script as Function, Script as Uint8Array, Script as URL } from "node:vm";
import { Gzip as Set } from "node:zlib";

console.log(new Date({ message: "d" }).message, new TypeError({ message: "t" }).code);
console.log(typeof new Map().strictEqual, typeof new Set().write, new RegExp().listening);
console.log(new Function("5").runInThisContext(), new Uint8Array("6").runInThisContext(), new URL("7").runInThisContext());
const worker = new (Worker as any)({ id: 7, state: "online" });
console.log(worker.id, worker.state, worker instanceof Worker, typeof worker.send);
console.log(new globalThis.Date(0).getTime(), new globalThis.Uint8Array(2).length);
