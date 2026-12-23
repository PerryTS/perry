// A program that replaces a function of a node: module gets its replacement at
// every call, with the module as `this`, and the original stays the original.
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import util from "node:util";

const missing = "/perry-no-such-file";
const attempt = (label: string, f: () => unknown) => {
  try {
    console.log(label, f());
  } catch (e: any) {
    console.log(label, e.code ?? e.message);
  }
};

const readFileSync = fs.readFileSync;
(fs as any).readFileSync = function (...a: any[]) {
  console.log("in", this === fs, a.length);
  return (readFileSync as any).apply(this, a);
};
attempt("member", () => fs.readFileSync(missing));
attempt("encoding", () => fs.readFileSync(missing, "utf8"));
attempt("computed", () => fs["readFileSync"](missing));
attempt("optional", () => fs.readFileSync?.(missing));
attempt("optional receiver", () => fs?.readFileSync(missing));
attempt("spread", () => fs.readFileSync(...([missing, "utf8"] as const)));
attempt("original", () => readFileSync(missing));

// A wrapper installed under a run-time key calls the original once.
const wrapped: string[] = [];
const all: any = fs;
for (const name of ["writeFileSync", "existsSync", "statSync"]) {
  const original = all[name];
  all[name] = function (...a: any[]) {
    wrapped.push(name);
    return original.apply(this, a);
  };
  attempt("captured", () => original(missing + "/x", "y"));
}
attempt("existsSync", () => fs.existsSync(missing));
attempt("statSync", () => fs.statSync(missing));
attempt("writeFileSync", () => fs.writeFileSync(missing + "/x", "y"));
console.log(wrapped.join());

// A wrapper that calls the member again meets itself, not the native function.
let depth = 0;
const accessSync = all["accessSync"];
all["accessSync"] = function (p: string) {
  return ++depth < 3 ? fs.accessSync(p) : accessSync(p);
};
attempt("recursive", () => fs.accessSync(missing));
console.log(depth);

const readFile = fs.promises.readFile;
(fs.promises as any).readFile = function (p: string) {
  return "promises " + (this === fs.promises) + " " + p;
};
attempt("promises", () => fs.promises.readFile("p"));
(fs.promises as any).readFile = readFile;

(crypto as any).randomUUID = () => "uuid";
(crypto as any).createHash = (name: string) => ({ update: () => ({ digest: () => name }) });
(os as any).platform = () => "platform";
(path as any).join = (...a: string[]) => a.join("+");
(util as any).format = (...a: unknown[]) => a.length;
attempt("crypto", () => crypto.randomUUID());
attempt("chain", () => crypto.createHash("sha256").update("x").digest("hex"));
attempt("os", () => os.platform());
attempt("path", () => path.join("a", "b"));
attempt("util", () => util.format("%s", 1));

// Restoring the original restores the call.
(fs as any).readFileSync = readFileSync;
attempt("restored", () => fs.readFileSync(missing));
