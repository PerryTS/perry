// read() and enqueue() call the source's pull() before they return, so a chunk
// that pull() enqueues at once is there one microtask earlier than from a queued call.
const log: string[] = [];
let tick = 0;
let counting = false;
const clock = () => {
  if (counting && tick < 60) {
    tick++;
    queueMicrotask(clock);
  }
};

async function reads(name: string, stream: ReadableStream) {
  await new Promise((done) => setTimeout(done, 0));
  const seen: string[] = [];
  const reader = stream.getReader();
  tick = 0;
  counting = true;
  clock();
  for (;;) {
    const { done, value } = await reader.read();
    seen.push((done ? "end" : value[0]) + "@" + tick);
    if (done) break;
  }
  counting = false;
  console.log(name, seen.join(" "));
}

const source = (type?: "bytes") => {
  let next = 1;
  return new ReadableStream({
    type,
    pull(c) {
      if (next < 5) c.enqueue(new Uint8Array([next++]));
      else c.close();
    },
  } as UnderlyingDefaultSource, { highWaterMark: 0 });
};
const wrap = (stream: ReadableStream) => {
  const reader = stream.getReader();
  return new ReadableStream({
    async pull(c) {
      const { done, value } = await reader.read();
      if (done) c.close();
      else c.enqueue(value);
    },
  }, { highWaterMark: 0 });
};

async function main() {
  const lazy = new ReadableStream({
    pull(c) {
      log.push("pull");
      c.enqueue("chunk");
    },
  }, { highWaterMark: 0 });
  await null;
  const reader = lazy.getReader();
  const first = reader.read();
  log.push("read returned");
  await first;
  console.log(log.join(", "));

  await reads("plain", source());
  await reads("bytes", source("bytes"));
  await reads("wrapped", wrap(source()));
  await reads("wrapped twice", wrap(wrap(source("bytes"))));

  // A pull() that throws rejects the read; read() itself returns.
  const failing = new ReadableStream({ pull() { throw new Error("no more"); } }, { highWaterMark: 0 });
  await null;
  const failed = failing.getReader().read();
  console.log("returned a promise", failed instanceof Promise);
  console.log(await failed.catch((e: Error) => e.message));

  // A queue that is never full does not keep the program inside pull().
  let calls = 0;
  const endless = new ReadableStream({
    pull(c) {
      if (++calls < 2000) c.enqueue(calls);
    },
  }, { highWaterMark: Infinity });
  await null;
  console.log("one call at a time", calls);
  await new Promise((done) => setTimeout(done, 5));
  console.log("all calls", calls, (await endless.getReader().read()).value);
}
main();
