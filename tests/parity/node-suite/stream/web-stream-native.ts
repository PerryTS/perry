// Blob.stream -> pipeThrough(DecompressionStream) -> Response.arrayBuffer: every value is native-born.
const gz = new Uint8Array([31, 139, 8, 0, 0, 0, 0, 0, 2, 3, 203, 72, 205, 201, 201, 87, 40, 72, 45, 42, 170, 4, 0, 247, 126, 144, 103, 11, 0, 0, 0]);
async function run(src: Uint8Array): Promise<void> {
  const d = new DecompressionStream("gzip");
  const s = new Blob([src]).stream().pipeThrough(d);
  const r = new Response(s);
  const ab = await r.arrayBuffer();
  const v = new Uint8Array(ab);
  console.log(ab.byteLength, v.length, new TextDecoder().decode(v));
  const reader = new Blob([src]).stream().pipeThrough(new DecompressionStream("gzip")).getReader();
  let n = 0;
  for (;;) {
    const c = await reader.read();
    if (c.done) break;
    n += c.value.byteLength;
  }
  console.log(n, Math.max(n, 1));
}
run(gz);
