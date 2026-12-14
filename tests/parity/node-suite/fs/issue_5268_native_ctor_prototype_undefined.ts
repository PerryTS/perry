// Regression test for #5268: native-module constructor *class* exports must expose a real
// `.prototype` object so the userland subclass idioms used by graceful-fs / fs-extra / pino don't
// throw `TypeError: Object prototype may only be an Object or null: undefined`.
import * as fs from "node:fs";
import { EventEmitter } from "node:events";

// Native constructor classes expose an object .prototype (not undefined).
const rsProto = (fs as any).ReadStream.prototype;
const wsProto = (fs as any).WriteStream.prototype;
const eeProto = (EventEmitter as any).prototype;
console.log("rs:", typeof rsProto === "object" && rsProto !== null);
console.log("ws:", typeof wsProto === "object" && wsProto !== null);
console.log("ee:", typeof eeProto === "object" && eeProto !== null);

// graceful-fs's ReadStream pattern: Object.create(Ctor.prototype).
const sub = Object.create((fs as any).ReadStream.prototype);
console.log("create:", typeof sub === "object" && sub !== null);
console.log("chain:", Object.getPrototypeOf(sub) === (fs as any).ReadStream.prototype);

// pino's proto.js pattern: setPrototypeOf(prototype, EventEmitter.prototype).
const prototype: any = { child() { return null; } };
Object.setPrototypeOf(prototype, (EventEmitter as any).prototype);
console.log("setproto:", true);

// Node's callback-style JavaScript wrapper exports also expose a prototype.
const readFileProto = (fs as any).readFile.prototype;
console.log("readFile:", typeof readFileProto === "object" && readFileProto !== null);
