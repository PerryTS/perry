// A program TransformStream: its transform callback runs with the source chunks; the chunks it enqueues are program objects.
const seen: Uint8Array[] = [];
const box = { n: 0 };
const ts = new TransformStream<Uint8Array, { len: number; box: { n: number } }>({
  transform(chunk, ctl) {
    box.n += chunk.byteLength;
    seen.push(chunk);
    ctl.enqueue({ len: chunk.byteLength, box });
  },
});
async function go(): Promise<void> {
  const out = new Blob([new Uint8Array([1, 2, 3])]).stream().pipeThrough(ts);
  const r = out.getReader();
  for (;;) {
    const c = await r.read();
    if (c.done) break;
    console.log(c.value.len, c.value.box === box, box.n);
  }
  console.log(seen.length, seen[0][2], Math.max(box.n, 0));
}
go();
