// A member of a host function or module object that holds an object is true in
// a condition, however the program names the function.
import assert from "node:assert";
import fs from "node:fs";
import http from "node:http";
import https from "node:https";
import Module from "node:module";
import { promisify } from "node:util";
const yes = (v: any) => (v ? "yes" : "no");
console.log("globals",
  setTimeout.prototype ? 1 : 0, (setInterval as any).prototype ? 1 : 0, (setImmediate as any).prototype ? 1 : 0,
  clearTimeout.prototype ? 1 : 0, (clearInterval as any).prototype ? 1 : 0, (clearImmediate as any).prototype ? 1 : 0,
  queueMicrotask.prototype ? 1 : 0, structuredClone.prototype ? 1 : 0,
  atob.prototype ? 1 : 0, btoa.prototype ? 1 : 0, (fetch as any).prototype ? 1 : 0);
console.log("no prototype", yes(parseInt.prototype), yes((isNaN as any).prototype), yes(Math.max.prototype));
const p = queueMicrotask.prototype;
if (!p) console.log("lost"); else console.log("held", typeof p, p.constructor === queueMicrotask);
console.log("operators", !setTimeout.prototype, !!setTimeout.prototype, yes(setTimeout.prototype && 1),
  yes(setTimeout.prototype || 0), yes(setTimeout.prototype ?? 0), typeof (setTimeout as any)?.prototype);
class Holder { proto: any; constructor(f: any) { this.proto = f.prototype; } }
console.log("field", new Holder(structuredClone).proto ? 1 : 0);
const f: any = http.createServer, g: any = fs.readFile, h: any = promisify;
console.log("module functions", yes(f.prototype), yes(g.prototype), yes(h.prototype), yes((assert as any).prototype),
  yes((assert.strict as any).prototype), yes((http.Server as any).prototype));
console.log("agents", yes((http.globalAgent as any)._events), yes((https.globalAgent as any)._events),
  (http.globalAgent as any)._eventsCount, (http.globalAgent as any)._maxListeners);
const ext: any = (Module as any)._extensions;
console.log("extensions", yes(ext[".js"]), yes(ext[".json"]), yes(ext[".node"]), yes(ext[".none"]));
const l: any = fs;
console.log("lchmod", yes(l.lchmod) === yes(typeof l.lchmod === "function"), yes(l.lchmodSync) === yes(typeof l.lchmodSync === "function"));
