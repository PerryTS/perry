// A subclassed ReadableStream as the source of pipeThrough(DecompressionStream).
const gz = new Uint8Array([31, 139, 8, 0, 0, 0, 0, 0, 2, 3, 203, 72, 205, 201, 201, 87, 40, 72, 45, 42, 170, 4, 0, 247, 126, 144, 103, 11, 0, 0, 0]);
class Src extends ReadableStream<Uint8Array> {
  pulls = 0;
  label(): string { return "src"; }
}
const src = new Src({ start(c) { c.enqueue(gz); c.close(); } });
async function go(): Promise<void> {
  const out = src.pipeThrough(new DecompressionStream("gzip"));
  const ab = await new Response(out).arrayBuffer();
  console.log(src.label(), src.pulls, ab.byteLength, new TextDecoder().decode(new Uint8Array(ab)), out instanceof ReadableStream, out === (src as any));
  console.log(Math.max(ab.byteLength, 1));
}
go();
