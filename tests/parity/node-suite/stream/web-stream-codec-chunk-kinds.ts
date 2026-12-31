// A codec stream reads the bytes of a buffer or a view and rejects every other
// chunk.
const parse = (text: string): any => JSON.parse('{"v":' + text + "}").v;
const texts = ["2.5e-310", "1.3906711615670009e-309", "-2.5e-310", "0", "5", "1.1", "true", "null", "{}", "[1]"];
const makes: Record<string, () => any> = {
  gzip: () => new CompressionStream("gzip"),
  "deflate-raw": () => new CompressionStream("deflate-raw"),
  gunzip: () => new DecompressionStream("gzip"),
  "text decoder": () => new TextDecoderStream(),
};
for (const name of Object.keys(makes)) {
  for (const text of texts) {
    const pair = makes[name]();
    const writer = pair.writable.getWriter();
    writer.closed.catch(() => {});
    const read = pair.readable.getReader().read().then(() => "read", (e: any) => e.name);
    const wrote = await writer.write(parse(text)).then(() => "written", (e: any) => e.name);
    console.log(name, text, wrote, await read);
  }
}
const piped = new ReadableStream({ start(c) { c.enqueue(parse("2.5e-310")); c.close(); } });
await new Response(piped.pipeThrough(new CompressionStream("gzip") as any)).bytes().then(
  () => console.log("piped"),
  (e: any) => console.log("piped", e.name),
);
