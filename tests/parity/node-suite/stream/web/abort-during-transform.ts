// writer.abort() waits for the transform() or the flush() in flight: its
// chunks still reach the reader, and only then does the readable side fail.
const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

type Watch = (name: string, promise: Promise<any>) => void;

async function run(
  title: string,
  transformer: (log: (line: string) => void) => any,
  body: (writer: any, reader: any, watch: Watch) => Promise<void>,
) {
  const lines: string[] = [];
  const watch: Watch = (name, promise) => {
    promise.then(
      (value) => lines.push(`${name}: ${JSON.stringify(value)}`),
      (error) => lines.push(`${name} rejected: ${error?.message ?? error}`),
    );
  };
  const stream = new TransformStream(transformer((line) => lines.push(line)));
  const writer = stream.writable.getWriter();
  const reader = stream.readable.getReader();
  watch("writer.closed", writer.closed);
  watch("reader.closed", reader.closed);
  writer.ready.catch(() => {});
  await wait(1);
  await body(writer, reader, watch);
  await wait(60);
  watch("next read", reader.read());
  await wait(1);
  console.log(`== ${title}\n${lines.join("\n")}`);
}

const enqueue = (log: (line: string) => void, controller: any, chunk: string) => {
  try {
    controller.enqueue(chunk);
    log(`enqueued ${chunk}`);
  } catch (error: any) {
    log(`enqueue threw ${error.name}`);
  }
};
const slowTransform = (log: (line: string) => void) => ({
  async transform(chunk: string, controller: any) {
    log(`transform ${chunk}`);
    await wait(20);
    enqueue(log, controller, chunk);
  },
});
const slowFlush = (log: (line: string) => void) => ({
  async flush(controller: any) {
    await wait(20);
    enqueue(log, controller, "tail");
  },
});
const failingFlush = () => ({
  async flush() {
    await wait(20);
    throw new Error("flush failed");
  },
});
const stop = () => new Error("stop");

await run("transform() runs", slowTransform, async (writer, reader, watch) => {
  watch("read", reader.read());
  watch("write", writer.write("a"));
  await wait(5);
  watch("abort", writer.abort(stop()));
});

await run("the write was just made", slowTransform, async (writer, reader, watch) => {
  watch("read", reader.read());
  await wait(1);
  watch("write", writer.write("a"));
  watch("abort", writer.abort(stop()));
});

await run("a write and a close wait too", slowTransform, async (writer, reader, watch) => {
  watch("read", reader.read());
  watch("write", writer.write("a"));
  await wait(5);
  const second = writer.write("b").catch((error: any) => error.message);
  watch("close", writer.close());
  watch("abort", writer.abort(stop()));
  console.log("second write:", await second);
});

await run("flush() runs", slowFlush, async (writer, reader, watch) => {
  watch("read", reader.read());
  watch("close", writer.close());
  await wait(5);
  watch("abort", writer.abort(stop()));
});

await run("flush() fails", failingFlush, async (writer, reader, watch) => {
  watch("read", reader.read());
  watch("close", writer.close());
  await wait(5);
  watch("abort", writer.abort(stop()));
});

{
  // The chunk also reaches the branches of a tee and of a nested tee.
  const stream = new TransformStream(slowTransform(() => {}));
  const [a, b] = stream.readable.tee();
  const readers = [...a.tee(), b].map((branch) => branch.getReader());
  const read = () =>
    Promise.all(readers.map((reader) => reader.read().then((r) => r.value, (e) => e.message)));
  const writer = stream.writable.getWriter();
  for (const promise of [writer.closed, writer.ready]) promise.catch(() => {});
  const first = read();
  writer.write("a").catch(() => {});
  await wait(5);
  await writer.abort(stop());
  console.log("== branches", await first, await read());
}

const encoder = new TextEncoderStream();
const encoderWriter: any = encoder.writable.getWriter();
const encoderReader = encoder.readable.getReader();
for (const promise of [encoderWriter.closed, encoderWriter.ready, encoderReader.closed]) {
  promise.catch(() => {});
}
const encoded = encoderReader.read();
let abort: Promise<void> | undefined;
const write = encoderWriter.write({
  toString() {
    abort = encoderWriter.abort(stop());
    return "x";
  },
});
console.log("== the chunk's toString() aborts");
console.log(await write, new TextDecoder().decode((await encoded).value), await abort);
