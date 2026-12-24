// A call of a member the program writes reads the member once, before the
// arguments, and calls what it read with the module as `this`.
import fs from "node:fs";
import os from "node:os";
import * as osns from "node:os";
import path from "node:path";
import util from "node:util";

const show = (name: string, ...v: unknown[]) => console.log(name, ...v);
const error = (f: () => unknown) => {
  try {
    return f();
  } catch (e) {
    return `${(e as Error).name}: ${(e as Error).message}`;
  }
};
const always = process.argv.length > 0;

// Holders the calls below name; each is asked before, during and after.
const G = globalThis as any;
function calls() {
  return [
    typeof process.cwd(),
    fs.existsSync("/"),
    os.platform() === process.platform,
    path.join("a", "..", "b"),
    path.posix.join("a", "b"),
    util.isDeepStrictEqual([1], [1]),
    util.types.isDate(new Date(0)),
    console.assert(true),
    typeof crypto.randomUUID(),
    Buffer.concat([Buffer.from("a"), Buffer.from("b")]).length,
    Buffer.isBuffer(Buffer.from("a")),
    Uint8Array.of(1, 2).length,
    typeof process.hrtime.bigint(),
  ];
}
const holders: [string, any, string][] = [
  ["process.cwd", process, "cwd"],
  ["fs.existsSync", fs, "existsSync"],
  ["os.platform", os, "platform"],
  ["path.join", path, "join"],
  ["util.isDeepStrictEqual", util, "isDeepStrictEqual"],
  ["util.types.isDate", util.types, "isDate"],
  ["console.assert", console, "assert"],
  ["Buffer.concat", Buffer, "concat"],
  ["Buffer.isBuffer", Buffer, "isBuffer"],
  ["Uint8Array.of", Uint8Array, "of"],
];
show("original", ...calls());

if (always) {
  // Replaced by a static name: `this` is the holder, the arguments arrive.
  const kept = holders.map(([, h, m]) => h[m]);
  const own = holders.map(([, h, m]) => Object.getOwnPropertyDescriptor(h, m));
  const seen = (holder: unknown) =>
    function (this: unknown, ...args: unknown[]) {
      return `${this === holder}/${args.length}`;
    };
  (process as any).cwd = seen(process);
  (fs as any).existsSync = seen(fs);
  (os as any).platform = seen(os);
  (path as any).join = seen(path);
  (util as any).isDeepStrictEqual = seen(util);
  (util.types as any).isDate = seen(util.types);
  (console as any).assert = seen(console);
  (crypto as any).randomUUID = seen(crypto);
  (Buffer as any).concat = seen(Buffer);
  (Buffer as any).isBuffer = seen(Buffer);
  (Uint8Array as any).of = seen(Uint8Array);
  (process.hrtime as any).bigint = seen(process.hrtime);
  show("replaced", process.cwd(), fs.existsSync("/"), os.platform(), path.join("a", "b"));
  show("replaced", util.isDeepStrictEqual(1, 1), util.types.isDate(1), console.assert(true));
  show("replaced", crypto.randomUUID(), Buffer.concat([]), Buffer.isBuffer(1), Uint8Array.of(1, 2));
  show("replaced", process.hrtime.bigint());
  show("import * keeps", osns.platform() === process.platform);

  // The member is read before the arguments run.
  const swap = <T>(h: any, m: string, v: T) => {
    h[m] = () => "too late";
    return v;
  };
  show("order", os.platform.call === Function.prototype.call, path.join(swap(path, "join", "a"), "b"));
  show("order", (Buffer as any).concat(swap(Buffer, "concat", [])), (Buffer as any).concat());
  show("order", (process as any).cwd(swap(process, "cwd", 1)), process.cwd());

  // Deleted: nothing left to call, then what the prototype has.
  delete (os as any).platform;
  delete (process as any).cwd;
  delete (console as any).assert;
  delete (Buffer as any).concat;
  show("deleted", error(() => os.platform()));
  show("deleted", error(() => process.cwd()));
  show("deleted", error(() => console.assert(true)));
  show("deleted", error(() => Buffer.concat([])));
  Object.setPrototypeOf(os, {
    platform(this: unknown) {
      return `inherited ${this === os}`;
    },
  });
  show("inherited", os.platform());

  // No function.
  (path as any).join = 5;
  (fs as any).existsSync = undefined;
  show("no function", error(() => path.join("a")));
  show("no function", error(() => fs.existsSync("/")));

  // An accessor runs once per call, with the holder as `this`.
  let reads = 0;
  Object.defineProperty(os, "platform", {
    configurable: true,
    get(this: unknown) {
      reads++;
      const holder = this;
      return function (this: unknown) {
        return `${holder === os}/${this === os}`;
      };
    },
  });
  show("accessor", os.platform(), os.platform(), reads);
  Object.defineProperty(Buffer, "concat", {
    configurable: true,
    get(this: unknown) {
      reads++;
      return () => this === Buffer;
    },
  });
  show("accessor", Buffer.concat([]), reads);

  // The whole console replaced, then put back.
  const real = console;
  let other: unknown[] = [];
  G.console = { assert: (...a: unknown[]) => (other = a), log: real.log };
  console.assert(false, "x");
  G.console = real;
  show("other console", ...other);

  // Restored by a store.
  holders.forEach(([, h, m], i) => {
    delete h[m];
    // `Uint8Array.of` is inherited: nothing own to put back.
    if (own[i]) h[m] = kept[i];
  });
  show("restored", ...holders.map(([, h, m], i) => h[m] === kept[i]));
  show("restored", typeof process.cwd(), fs.existsSync("/"), os.platform() === process.platform, path.join("a", "..", "b"));
  show("restored", util.isDeepStrictEqual([1], [1]), util.types.isDate(new Date(0)), console.assert(true));
  show("restored", Buffer.concat([Buffer.from("a"), Buffer.from("b")]).length, Buffer.isBuffer(1), Uint8Array.of(1, 2).length);
}
