// A released reader's cancel() rejects with a TypeError made before its
// promise.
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
  const rs = new ReadableStream<number>({ start(c) { c.enqueue(1); } });
  const reader = rs.getReader();
  reader.releaseLock();
  for (let i = 0; i < 3; i++) await refused("cancel " + i, () => reader.cancel("x"));
  await refused("stream", () => rs.cancel("x"));
}
run();
