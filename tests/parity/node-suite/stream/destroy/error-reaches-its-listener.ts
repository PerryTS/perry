import { PassThrough, Readable, Writable } from "node:stream";
import { pipeline } from "node:stream/promises";
// destroy(err) sets `errored` at once, but whoever consumes the stream waits
// for the 'error' event. Giving up before it would leave the event unhandled.
const settle = () => new Promise((r) => setTimeout(r, 5));
process.on("uncaughtException", (e) => console.log("UNCAUGHT", e.message));
const source = (): any => {
  const s = new Readable({ read() {} });
  s.push("a");
  s.push("b");
  return s;
};
const report = async (name: string, run: () => Promise<unknown>): Promise<void> => {
  try {
    console.log(name, "done", await run());
  } catch (e: any) {
    console.log(name, "rejects", e.message);
  }
  await settle();
};
async function main(): Promise<void> {
  await report("destroy in the loop", async () => {
    const s = source();
    for await (const c of s) {
      console.log("chunk", String(c));
      s.destroy(new Error("x"));
      console.log("errored", s.errored?.message, s._readableState.errorEmitted);
    }
  });
  await report("destroy between two next() calls", async () => {
    const s = source();
    const it = s[Symbol.asyncIterator]();
    await it.next();
    s.destroy(new Error("x"));
    return it.next();
  });
  await report("destroy, then a loop", async () => {
    const s = source();
    s.destroy(new Error("x"));
    for await (const c of s) console.log("chunk", String(c));
  });
  await report("destroy, then toArray", async () => {
    const s = source();
    s.destroy(new Error("x"));
    return s.toArray();
  });
  await report("toArray, then destroy", async () => {
    const s = source();
    const all = s.toArray();
    s.destroy(new Error("x"));
    return all;
  });
  await report("pipeline", async () => {
    const s = source();
    const all = pipeline(s, new Writable({ write(_c, _e, cb) { cb(); } }));
    s.destroy(new Error("x"));
    return all;
  });
  // After 'end' the stream is destroyed too, but it was not cut short.
  for (const event of ["end", "close"]) {
    await report("loop after '" + event + "'", async () => {
      const s = source();
      s.push(null);
      s.resume();
      await new Promise((r) => s.once(event, r));
      for await (const c of s) console.log("chunk", String(c));
    });
  }
  await report("two loops", async () => {
    const s = source();
    s.push(null);
    for await (const c of s) console.log("chunk", String(c));
    for await (const c of s) console.log("again", String(c));
  });
  // Without a 'close' event to come.
  for (const err of [undefined, new Error("x")]) {
    await report("emitClose: false, " + (err ? "destroy(err)" : "destroy()"), async () => {
      const s: any = new Readable({ read() {}, emitClose: false });
      s.push("a");
      s.destroy(err);
      for await (const c of s) console.log("chunk", String(c));
    });
  }
  await report("after the event", async () => {
    const s = source();
    s.on("error", () => {});
    s.destroy(new Error("x"));
    await settle();
    console.log("errored", s.errored?.message, s._readableState.errorEmitted);
    return s.toArray();
  });
  // `_destroy` drops the error, so no 'error' comes, and without `emitClose`
  // no 'close' either.
  for (const emitClose of [true, false]) {
    for (const how of ["next", "toArray"]) {
      await report(`dropped error, emitClose ${emitClose}, ${how}`, async () => {
        const s: any = new Readable({ read() {}, emitClose, destroy(_e, done) { done(); } });
        s.destroy(new Error("x"));
        const late = new Promise((r) => setTimeout(r, 50, "still waits"));
        return Promise.race([how === "next" ? s[Symbol.asyncIterator]().next() : s.toArray(), late]);
      });
    }
  }
  // The events are over, and there is still data that nobody read. A listener
  // that throws keeps 'close' from being emitted.
  const listeners: [string, ((e: Error) => void) | undefined][] = [
    ["no listener", undefined],
    ["a listener", () => {}],
    ["a listener that throws", () => { throw new Error("listener"); }],
  ];
  const kinds: [string, () => any][] = [
    ["buffered", source],
    ["empty", () => new Readable({ read() {} })],
    ["emitClose: false", () => { const s = new Readable({ read() {}, emitClose: false }); s.push("a"); return s; }],
    ["PassThrough", () => { const s = new PassThrough(); s.write("a"); return s; }],
  ];
  for (const [kind, make] of kinds) {
    for (const [name, listener] of listeners) {
      const s = make();
      if (listener) s.on("error", listener);
      s.destroy(new Error("x"));
      await settle();
      for (const how of ["loop", "next", "toArray"]) {
        await report(`${kind}, ${name}, later ${how}`, async () => {
          const late = new Promise((r) => setTimeout(r, 50, "still waits"));
          const use = async () => {
            if (how === "toArray") return s.toArray();
            if (how === "next") return s[Symbol.asyncIterator]().next();
            for await (const c of s) console.log("chunk", String(c));
          };
          return Promise.race([use(), late]);
        });
      }
    }
  }
}
main();
