// A pipe ends after the last chunk it wrote: its shutdown action, its promise
// and the locks wait, also with room left in the sink's queue. A write that
// fails meanwhile is the pipe's error.
const wait = (n: number) => new Promise((r) => setTimeout(r, n));

async function run(kind: string, end: string, fails: boolean, prevent: boolean) {
  const log: string[] = [];
  let source: any;
  const src = new ReadableStream({
    start(c) { source = c; c.enqueue("a"); c.enqueue("b"); },
    cancel(e) { log.push("source cancel " + e.message); },
  });
  const write = async (v: any, c?: any) => {
    log.push("write " + v);
    await wait(10);
    log.push("written " + v);
    if (fails && v === "b") throw new Error("write");
    c?.enqueue?.(v);
  };
  let dest: any;
  if (kind === "sink") {
    dest = new WritableStream({
      write: (v) => write(v),
      close() { log.push("sink close"); },
      abort(e) { log.push("sink abort " + e.message); },
    }, { highWaterMark: 3 });
  } else {
    const t = new TransformStream({ transform: (v, c) => write(v, c) }, { highWaterMark: 3 }, { highWaterMark: 3 });
    dest = t.writable;
  }
  const stop = new AbortController();
  const done = src.pipeTo(dest, { preventClose: prevent, preventAbort: prevent, preventCancel: prevent, signal: stop.signal })
    .then(() => log.push("piped"), (e) => log.push("pipe error " + e.message))
    .then(() => log.push("locked " + src.locked + " " + dest.locked));
  await wait(3);
  if (end === "close") source.close();
  else if (end === "error") source.error(new Error("source"));
  else stop.abort(new Error("signal"));
  await done;
  console.log([kind, end, fails ? "write fails" : "write ok", prevent ? "prevented" : "default"].join(", ") + ":", log.join(" | "));
}

for (const kind of ["sink", "transform"])
  for (const end of ["close", "error", "signal"])
    for (const fails of [false, true])
      for (const prevent of [true, false]) await run(kind, end, fails, prevent);
