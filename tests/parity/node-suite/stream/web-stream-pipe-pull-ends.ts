// A pipe writes the chunk it took before it ends, also when the source's
// `pull()` for the next chunk aborts the pipe or ends the source.
const turn = () => new Promise<void>((done) => setTimeout(done, 2));

const run = async (
  name: string,
  prevent: boolean,
  source: (log: string[], abort: () => void) => ReadableStream,
  then?: (log: string[]) => void,
) => {
  const control = new AbortController();
  const log: string[] = [];
  const readable = source(log, () => control.abort(new Error("stop")));
  const sink = new WritableStream({
    write: (chunk) => void log.push(`write ${chunk}`),
    close: () => void log.push("close"),
    abort: (reason) => void log.push(`abort ${reason.message}`),
  });
  await turn();
  const options = { signal: control.signal, preventAbort: prevent, preventCancel: prevent };
  readable.pipeTo(sink, options).then(
    () => log.push("done"),
    (error) => log.push(`rejected ${error.message}`),
  );
  log.push("piping");
  await turn();
  then?.(log);
  await turn();
  console.log(`${name}${prevent ? ", prevented" : ""}: ${log.join(", ")}`);
};

const act = (name: string, c: ReadableStreamDefaultController, abort: () => void) => {
  if (name.startsWith("abort")) abort();
  if (name === "error") c.error(new Error("bad"));
  if (name === "close") c.close();
};

// The chunks are queued before the pipe starts.
for (const name of ["nothing", "abort", "abort later", "error", "close"]) {
  for (const prevent of [true, false]) {
    let pulls = 0;
    await run(`queued, ${name}`, prevent, (log, abort) =>
      new ReadableStream({
        start: (c) => ["a", "b", "c"].forEach((chunk) => c.enqueue(chunk)),
        pull(c) {
          log.push(`pull ${++pulls}`);
          if (pulls === (name === "abort later" ? 2 : 1)) act(name, c, abort);
        },
        cancel: (reason) => void log.push(`cancel ${reason.message}`),
      }, { highWaterMark: 3 }));
  }
}

// The pipe waits for the chunk: `enqueue()` serves it and calls `pull()`.
for (const name of ["nothing", "abort", "error", "close"]) {
  let armed = false;
  let controller!: ReadableStreamDefaultController;
  await run(`waiting, ${name}`, true, (log, abort) =>
    new ReadableStream({
      start: (c) => void (controller = c),
      pull(c) {
        if (!armed) return;
        armed = false;
        log.push("pull");
        act(name, c, abort);
      },
    }), (log) => {
    armed = true;
    controller.enqueue("a");
    log.push("enqueued");
  });
}

// The `pull()` that brings the chunk ends the pipe.
for (const name of ["abort", "error", "close"]) {
  let pulls = 0;
  await run(`pulled, ${name}`, true, (log, abort) =>
    new ReadableStream({
      pull(c) {
        if (++pulls > 2) return;
        c.enqueue(`${pulls}`);
        if (pulls === 2) act(name, c, abort);
      },
    }, { highWaterMark: 0 }));
}
