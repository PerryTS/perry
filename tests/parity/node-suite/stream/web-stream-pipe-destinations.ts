class Sink extends WritableStream<number> {}
function destination() {
  return {
    write(n: number) { console.log("write", n); },
    close() { console.log("close"); },
    abort(reason: string) { console.log("abort", reason); },
  };
}

function dynamic(source: any, sink: WritableStream<number>) {
  return source.pipeTo(sink);
}

async function check(subclass: boolean) {
  console.log("subclass", subclass);
  const sink = subclass ? new Sink(destination()) : new WritableStream(destination());
  const source = new ReadableStream({ start(c) { c.enqueue(1); c.close(); } });
  await source.pipeTo(sink, { preventClose: true });
  console.log("static", source.locked, sink.locked);

  await new ReadableStream({ start(c) { c.enqueue(2); c.close(); } })
    .pipeTo(sink, { preventClose: true });
  console.log("chained", sink.locked);

  const failed: any = new ReadableStream({ start(c) { c.error("kept"); } });
  try {
    await failed.pipeTo(sink, { preventAbort: true });
  } catch (reason) {
    console.log("kept open", reason, sink.locked);
  }

  await dynamic(new ReadableStream({ start(c) { c.enqueue(3); c.close(); } }), sink);
  console.log("dynamic", sink.locked);

  const last = subclass ? new Sink(destination()) : new WritableStream(destination());
  try {
    await new ReadableStream({ start(c) { c.error("failed"); } }).pipeTo(last);
  } catch (reason) {
    console.log("rejected", reason, last.locked);
  }
}

async function run() {
  await check(false);
  await check(true);
}
run();
