// pipeTo from a locked readable or to a locked writable rejects with a
// TypeError made before its promise.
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
  const rs = new ReadableStream<number>({ start(c) { c.enqueue(1); c.close(); } });
  const ws = new WritableStream<number>({ write(n) { console.log("sink", n); } });
  const reader = rs.getReader();
  for (let i = 0; i < 3; i++) await refused("readable " + i, () => rs.pipeTo(ws));
  reader.releaseLock();
  const writer = ws.getWriter();
  for (let i = 0; i < 3; i++) await refused("writable " + i, () => rs.pipeTo(ws));
  console.log("locked", rs.locked, ws.locked);
  writer.releaseLock();
  await refused("plain", () => rs.pipeTo(ws));
}
run();
