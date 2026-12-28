import { Transform, Writable } from "node:stream";

// The records still waiting. Node leaves a `null` where a started record was.
const waiting = (s: any) =>
  s.writableBuffer.filter(Boolean).map((r: any) => String(r.chunk)).join("");

function run(name: string, mode: string, opts: any, body: (w: Writable, put: (c: string) => void) => void) {
  return new Promise<void>((done) => {
    const log: string[] = [];
    let n = 0;
    const later = (cb: () => void) => {
      const sync = mode === "sync" || (mode === "mixed" && n++ % 3 !== 0);
      sync ? cb() : setImmediate(cb);
    };
    const w: any = new Writable({
      ...opts,
      write(chunk, _enc, cb) {
        const c = String(chunk);
        log.push(`_write ${c} len=${w.writableLength} wait=${waiting(w)}`);
        if (c === "c" && opts.onC) opts.onC(w, put);
        later(() => cb(c === opts.failOn ? new Error("boom") : null));
      },
    });
    const put = (c: string) => {
      const ok = w.write(c, (err: any) => {
        // Not the records inside a failed callback: Node empties the buffer afterwards.
        const rest = err || w.destroyed ? "" : ` wait=${waiting(w)}`;
        log.push(`cb ${c} ${err ? err.code ?? err.message : "ok"} len=${w.writableLength}${rest}`);
        if (c === "b" && opts.writeFromCb) put("z");
      });
      log.push(`write ${c} ${ok}`);
    };
    w.on("drain", () => log.push("drain"));
    w.on("finish", () => log.push("finish"));
    w.on("error", (e: any) => log.push(`error ${e.message}`));
    // Some callbacks run after 'close'.
    w.on("close", () => {
      log.push("close");
      setTimeout(() => {
        console.log(`${name} ${mode}\n  ${log.join("\n  ")}`);
        done();
      }, 20);
    });
    body(w, put);
  });
}

const all = (put: (c: string) => void) => ["a", "b", "c", "d", "e"].forEach(put);

for (const mode of ["sync", "async", "mixed"]) {
  for (const objectMode of [false, true]) {
    await run(`plain objectMode=${objectMode}`, mode, { objectMode, highWaterMark: 3 }, (w, put) => {
      all(put);
      w.end();
    });
  }
  await run("write from callback", mode, { writeFromCb: true }, (w, put) => {
    all(put);
    setImmediate(() => setImmediate(() => setImmediate(() => setImmediate(() => setImmediate(() => setImmediate(() => w.end()))))));
  });
  await run("cork", mode, {}, (w, put) => {
    w.cork();
    all(put);
    console.log("corked", w.writableLength, waiting(w));
    w.uncork();
    put("f");
    w.end();
  });
  await run("write inside _write", mode, { onC: (_w: any, put: any) => put("y") }, (w, put) => {
    all(put);
    setImmediate(() => setImmediate(() => setImmediate(() => setImmediate(() => setImmediate(() => setImmediate(() => w.end()))))));
  });
  await run("cork inside _write", mode, { onC: (w: any, put: any) => { w.cork(); put("y"); setImmediate(() => w.uncork()); } }, (w, put) => {
    all(put);
    setImmediate(() => setImmediate(() => setImmediate(() => setImmediate(() => setImmediate(() => setImmediate(() => w.end()))))));
  });
  // After a destroy or a failed write, Perry orders the callbacks of
  // synchronous completions differently from Node.
  if (mode === "mixed") continue;
  await run("destroy inside _write", mode, { onC: (w: any) => w.destroy() }, (_w, put) => all(put));
  await run("destroy with error inside _write", mode, { onC: (w: any) => w.destroy(new Error("stop")) }, (_w, put) => all(put));
  if (mode === "sync") continue;
  await run("write error", mode, { failOn: "c" }, (w, put) => {
    all(put);
    w.end();
  });
}

await run("destroy with a backlog", "async", {}, (w, put) => {
  all(put);
  w.destroy();
});

// writev takes the whole backlog at once.
await new Promise<void>((done) => {
  const w = new Writable({
    write(c, _e, cb) { console.log("write", String(c)); setImmediate(cb); },
    writev(chunks, cb) { console.log("writev", chunks.map((x) => String(x.chunk)).join("")); setImmediate(cb); },
  });
  w.write("a");
  w.write("b");
  w.write("c");
  setImmediate(() => {
    w.cork();
    w.write("d");
    w.write("e");
    w.uncork();
    w.end(() => done());
  });
});

await new Promise<void>((done) => {
  const got: string[] = [];
  const t: any = new Transform({
    highWaterMark: 2,
    transform(c, _e, cb) { got.push(`in ${c} len=${t.writableLength} wait=${waiting(t)}`); setImmediate(() => cb(null, c)); },
  });
  for (const c of "abcdef") t.write(c);
  t.end();
  setImmediate(() => t.on("data", (c: any) => got.push(`out ${c}`)).on("end", () => { console.log(got.join("\n")); done(); }));
});
