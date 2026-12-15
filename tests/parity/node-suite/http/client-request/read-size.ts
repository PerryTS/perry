// `res.read(size)`: at most `size` bytes, or characters after `setEncoding`.
import http from "node:http";

async function run(label: string, body: Buffer, encoding: BufferEncoding | null, size: number, untyped = false) {
  const chunks: string[] = [];
  await new Promise<void>((done) => {
    const server = http.createServer((_req, res) => res.end(body));
    server.listen(0, () => {
      http.get({ port: (server.address() as any).port }, (res) => {
        if (encoding) res.setEncoding(encoding);
        const loose: any = res;
        res.on("readable", () => {
          let chunk: any;
          while ((chunk = untyped ? loose.read(size) : res.read(size)) !== null) {
            chunks.push(typeof chunk === "string" ? chunk : chunk.toString("hex"));
          }
        });
        res.on("end", () => { server.close(); done(); });
      });
    });
  });
  console.log(label, JSON.stringify(chunks));
}

for (const untyped of [false, true]) {
  await run("bytes 1", Buffer.from("abcd"), null, 1, untyped);
  await run("bytes 3", Buffer.from("abcd"), null, 3, untyped);
  await run("bytes 9", Buffer.from("abcd"), null, 9, untyped);
  await run("utf8 1", Buffer.from("a€b"), "utf8", 1, untyped);
  await run("utf8 2", Buffer.from("€€€"), "utf8", 2, untyped);
  await run("utf8 truncated", Buffer.from([0x61, 0xe2, 0x82]), "utf8", 1, untyped);
  await run("utf8 invalid", Buffer.from([0xc0, 0xaf, 0x41]), "utf8", 2, untyped);
  await run("latin1 2", Buffer.from([251, 233, 97]), "latin1", 2, untyped);
  await run("utf16le 1", Buffer.from("ab", "utf16le"), "utf16le", 1, untyped);
  await run("hex 2", Buffer.from([1, 255]), "hex", 2, untyped);
  await run("base64 4", Buffer.from([1, 2, 3, 4]), "base64", 4, untyped);
}
