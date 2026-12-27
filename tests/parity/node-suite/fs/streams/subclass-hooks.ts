// A subclass of a file stream may replace any hook and reach the original through super.
import * as fs from "node:fs";
import { tmpdir } from "node:os";
const P = `${tmpdir()}/perry-stream-subclass.txt`;
const wait = (ms = 40) => new Promise((ok) => setTimeout(ok, ms));
const L = console.log;
const go = async (n: string, f: (g: string[]) => any) => {
  const g: string[] = [];
  fs.writeFileSync(P, "0123456789");
  try {
    await f(g);
  } catch (e: any) {
    g.push("T" + e.message);
  }
  await wait();
  L(n, g.join(), JSON.stringify(fs.readFileSync(P, "utf8")));
};
const ev = (s: any, g: string[]) => {
  for (const e of ["open", "ready", "finish", "end", "close", "error"])
    s.on(e, (x: any) => g.push(e + (x?.message ?? "")));
  return s;
};
await go("w _write", (g) => {
  class W extends fs.WriteStream {
    _write(c: any, e: any, cb: any) {
      g.push("_write" + c);
      super._write(Buffer.from(String(c).toUpperCase()), e, cb);
    }
  }
  const w = ev(new W(P), g);
  w.write("ab");
  w.end("cd");
});
await go("w _write nosuper", (g) => {
  class W extends fs.WriteStream {
    _write(c: any, e: any, cb: any) {
      g.push("_write" + c);
      cb();
    }
  }
  const w = ev(new W(P), g);
  w.write("ab");
  w.end("cd");
});
await go("w _destroy", (g) => {
  class W extends fs.WriteStream {
    _destroy(e: any, cb: any) {
      g.push("_destroy" + e);
      super._destroy(e, cb);
    }
  }
  const w = ev(new W(P), g);
  w.write("ab");
  w.end("cd");
});
await go("w _destroy err", (g) => {
  class W extends fs.WriteStream {
    _destroy(e: any, cb: any) {
      g.push("_destroy" + e?.message);
      super._destroy(e, (x: any) => {
        g.push("dcb");
        cb(x);
      });
    }
  }
  const w = ev(new W(P), g);
  w.write("ab");
  w.destroy(new Error("why"));
});
await go("w _final", (g) => {
  class W extends fs.WriteStream {
    _final(cb: any) {
      g.push("_final");
      cb();
    }
  }
  const w = ev(new W(P), g);
  w.write("ab");
  w.end("cd");
});
await go("w _writev", (g) => {
  class W extends fs.WriteStream {
    _writev(cs: any, cb: any) {
      g.push("_writev" + cs.length);
      super._writev!(cs, cb);
    }
  }
  const w = ev(new W(P), g);
  w.cork();
  w.write("ab");
  w.write("x");
  w.uncork();
  w.end("cd");
});
await go("w _construct", (g) => {
  class W extends fs.WriteStream {
    _construct(cb: any) {
      g.push("_construct");
      (fs.WriteStream.prototype as any)._construct.call(this, cb);
    }
  }
  const w = ev(new W(P), g);
  w.end("cd");
});
await go("w open/close", (g) => {
  class W extends fs.WriteStream {
    close(cb: any) {
      g.push("closem");
      return super.close(cb);
    }
  }
  const w = ev(new W(P), g);
  w.write("ab");
  w.close(() => g.push("ccb"));
});
await go("w autoClose false", (g) => {
  class W extends fs.WriteStream {
    _destroy(e: any, cb: any) {
      g.push("_destroy");
      super._destroy(e, cb);
    }
  }
  const w = ev(new W(P, { autoClose: false }), g);
  w.end("ab");
});
await go("r _read", (g) => {
  class R extends fs.ReadStream {
    _read(n: number) {
      g.push("_read" + n);
      super._read(n);
    }
  }
  const r = ev(new R(P, { highWaterMark: 4 }), g);
  r.on("data", (c: any) => g.push(String(c)));
});
await go("r _read own", (g) => {
  class R extends fs.ReadStream {
    i = 0;
    _read(n: number) {
      this.push(this.i++ < 2 ? "own" : null);
    }
  }
  const r = ev(new R(P, { highWaterMark: 4 }), g);
  r.on("data", (c: any) => g.push(String(c)));
});
await go("r _destroy", (g) => {
  class R extends fs.ReadStream {
    _destroy(e: any, cb: any) {
      g.push("_destroy" + e);
      super._destroy(e, cb);
    }
  }
  const r = ev(new R(P), g);
  r.on("data", (c: any) => g.push(String(c)));
});
await go("r destroy early", (g) => {
  class R extends fs.ReadStream {
    _destroy(e: any, cb: any) {
      g.push("_destroy" + e?.message);
      super._destroy(e, cb);
    }
  }
  const r = ev(new R(P), g);
  r.destroy(new Error("x"));
});
await go("r iter", async (g) => {
  class R extends fs.ReadStream {
    _read(n: number) {
      g.push("_read" + n);
      super._read(n);
    }
  }
  for await (const c of new R(P, { highWaterMark: 4 })) g.push(String(c));
});
await go("r pipe", async (g) => {
  class W extends fs.WriteStream {
    _write(c: any, e: any, cb: any) {
      g.push("_write" + c);
      super._write(c, e, cb);
    }
  }
  const w = ev(new W(P + "2"), g);
  // Chunks that wait for the open come as one `_writev`.
  await new Promise((ok) => w.once("ready", ok));
  fs.createReadStream(P, { highWaterMark: 6 }).pipe(w);
  await wait();
  g.push(fs.readFileSync(P + "2", "utf8"));
});
await go("inst _write", (g) => {
  const w: any = ev(fs.createWriteStream(P), g);
  const o = w._write;
  g.push(typeof o);
  w._write = function (c: any, e: any, cb: any) {
    g.push("_write" + c);
    o.call(this, c, e, cb);
  };
  w.write("ab");
  w.end("cd");
});
await go("proto", (g) => {
  g.push(
    ["_write", "_writev", "_destroy", "_construct", "close", "open", "_open"]
      .map(
        (k) => k + typeof (fs.WriteStream.prototype as any)[k] + typeof (fs.ReadStream.prototype as any)[k],
      )
      .join(),
  );
  g.push(typeof (fs.ReadStream.prototype as any)._read);
});
await go("plain sub", (g) => {
  class W extends fs.WriteStream {
    tag = 1;
    constructor(p: string) {
      super(p);
      g.push("ctor" + this.tag + this.path.toString().length);
    }
  }
  const w = ev(new W(P), g);
  w.write("ab");
  w.end("cd");
});
