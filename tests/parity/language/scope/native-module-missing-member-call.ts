// A call of a name that a node module does not export is the ordinary property
// read of the module's object, then a call with that object as `this`: a value
// that is not callable throws a TypeError, and an inherited function runs.
import os from "node:os";
import * as osNamespace from "node:os";
import path from "node:path";
import util from "node:util";
import fs from "node:fs";
import zlib from "node:zlib";
import crypto from "node:crypto";
import { createRequire } from "node:module";

const required = createRequire(import.meta.url)("node:url");

function attempt(label: string, f: () => unknown): void {
  try {
    console.log(label, f());
  } catch (e: any) {
    console.log(label, e instanceof TypeError, e.message);
  }
}

// Not exported: undefined, so no function.
attempt("default", () => (os as any).nope());
attempt("namespace", () => (osNamespace as any).nope());
attempt("path", () => (path as any).nope(1, 2));
attempt("require", () => required.nope());
attempt("console", () => (console as any).nope());
attempt("spread", () => (path as any).nope(...[1, 2]));

// Objects among a module's members.
attempt("path.posix", () => (path.posix as any).nope());
attempt("path.win32", () => (path.win32 as any).nope());
attempt("util.types", () => (util.types as any).nope());
try {
  (fs.promises as any).nope();
} catch (e: any) {
  console.log("fs.promises", e instanceof TypeError);
}

// The receiver kept in a variable, a parameter and a property.
const kept: any = path;
attempt("kept", () => kept.nope());
const call = (module: any) => module.nope();
attempt("parameter", () => call(util));
const holder: any = { path };
attempt("property", () => holder.path.nope());
for (const module of [fs, zlib, crypto, process] as any[]) {
  attempt("each", () => module.nope());
}
const { nope } = path as any;
attempt("destructured", () => nope());

// An optional call of a missing member does not call.
let ran = 0;
attempt("optional", () => (path as any).nope?.(ran++));
attempt("optional kept", () => kept.nope?.(ran++));
console.log("optional arguments", ran);

// The arguments run before the call throws.
attempt("arguments", () => (path as any).nope(ran++));
console.log("arguments ran", ran);

// A value that is no function.
attempt("constant", () => (path as any).sep());
attempt("constants", () => (os as any).constants());

// A name computed at run time.
const name = ["no", "pe"].join("");
attempt("computed", () => typeof (path as any)[name]);
try {
  (path as any)[name]();
} catch (e: any) {
  console.log("computed call", e instanceof TypeError);
}

// An inherited function runs with the module's object as `this`.
let n: any = 1;
Object.setPrototypeOf(os, {
  extra() {
    n = "s";
    return 0;
  },
  self() {
    return this === os;
  },
  get made() {
    return (a: number) => a + (this === os ? 1 : 0);
  },
  data: 5,
});
attempt("inherited", () => (os as any).extra());
console.log(n + 1, (os as any).data);
attempt("inherited this", () => (os as any).self());
attempt("inherited accessor", () => (os as any).made(41));
attempt("inherited data", () => (os as any).data());
attempt("inherited missing", () => (os as any).nope());
attempt("own", () => (os as any).platform() === process.platform);

// Members the program adds, replaces and deletes.
(util as any).added = function (this: any, a: number) {
  return [this === util, a];
};
attempt("added", () => (util as any).added(3));
delete (util as any).added;
attempt("deleted", () => (util as any).added(3));
(util as any).added = 7;
attempt("added data", () => (util as any).added(3));

// Object.prototype is where the lookup ends.
attempt("Object.prototype", () => (path as any).hasOwnProperty("join"));
attempt("toString", () => (path as any).toString());
attempt("valueOf", () => (path as any).valueOf() === path);

// Names the module's functions have inside the runtime are no members.
attempt("eol", () => (os as any).eol());
attempt("devNull", () => (os as any).devNull());
attempt("isMap", () => (util as any).isMap(new Map()));

// Members that exist keep working through a kept receiver.
const kepts: any[] = [performance, process, crypto, util.types];
attempt("performance", () => typeof kepts[0].now());
attempt("loadEnvFile", () => typeof kepts[1].loadEnvFile);
attempt("loadEnvFile call", () => {
  try {
    kepts[1].loadEnvFile("/no/such/file");
  } catch (e: any) {
    return e.code;
  }
});
attempt("crypto", () => kepts[2].createHash("md5").update("a").digest("hex"));
attempt("types", () => kepts[3].isDate(new Date()));
