// A released writer's write() rejects with a TypeError made before its
// promise (the writer registry lock is released first).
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
  const ws = new WritableStream<number>({ write(n) { console.log("sink", n); } });
  const writer = ws.getWriter();
  await writer.write(1);
  writer.releaseLock();
  for (let i = 0; i < 3; i++) await refused("write " + i, () => writer.write(i));
}
run();
