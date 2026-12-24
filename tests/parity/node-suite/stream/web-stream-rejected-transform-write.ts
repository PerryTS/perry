// A TransformStream writer's write() after close rejects with a TypeError,
// after abort with the abort reason; both are made before the promise.
// The refusal allocates its TypeError around the returned promise, so the
// loop keeps the heap busy on both sides of the call.
async function refused(label: string, call: () => Promise<unknown>) {
  const garbage: number[][] = [];
  for (let i = 0; i < 200; i++) garbage.push(new Array(64).fill(i));
  const pending = call();
  for (let i = 0; i < 200; i++) garbage.push(new Array(64).fill(i));
  try {
    await pending;
    console.log(label, "fulfilled");
  } catch (e) {
    const err = e as { name?: string; message?: string; code?: string; tag?: string };
    console.log(label, "rejected", err instanceof TypeError, err.name, err.tag ?? "-");
  }
  console.log(label, "kept", garbage.length);
}

async function run() {
  const closed = new TransformStream<number, number>();
  closed.readable.getReader().read().then(() => {});
  const closedWriter = closed.writable.getWriter();
  await closedWriter.close();
  for (let i = 0; i < 3; i++) await refused("closed " + i, () => closedWriter.write(i));
  const aborted = new TransformStream<number, number>();
  const abortedWriter = aborted.writable.getWriter();
  abortedWriter.closed.catch(() => {});
  await abortedWriter.abort({ tag: "boom" });
  for (let i = 0; i < 3; i++) await refused("aborted " + i, () => abortedWriter.write(i));
}
run();
