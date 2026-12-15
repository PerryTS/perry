import http from "node:http";

// The server flushes each part as its own chunk.
async function run(enc: any, parts: number[][]) {
  const out: string[] = [];
  await new Promise<void>((done) => {
    const server = http.createServer(async (_q, r) => {
      for (const p of parts) { r.write(Buffer.from(p)); await new Promise((f) => setTimeout(f, 60)); }
      r.end();
    });
    server.listen(0, () => {
      http.get({ port: (server.address() as any).port }, (res) => {
        res.setEncoding(enc);
        res.on("data", (d: any) => out.push(d));
        res.on("end", () => { server.close(); done(); });
      });
    });
  });
  console.log(enc, JSON.stringify(out));
}
const euro = [[0x61, 0xe2], [0x82], [0xac, 0x62]];
await run("utf8", euro);
await run("utf8", [[0x61, 0xe2, 0x82]]);
await run("base64url", [[251, 255, 254, 255], [239]]);
await run("utf16le", [[0x61, 0x00, 0x3d, 0xd8]]);
await run("latin1", [[251, 233]]);

// `read()` from `'readable'`: how the text is cut differs, so compare it whole.
async function readAll(enc: any, body: number[]) {
  let text = "";
  await new Promise<void>((done) => {
    const server = http.createServer((_q, r) => r.end(Buffer.from(body)));
    server.listen(0, () => {
      http.get({ port: (server.address() as any).port }, (res) => {
        res.setEncoding(enc);
        res.on("readable", () => { let d: any; while ((d = res.read()) !== null) text += d; });
        res.on("end", () => { server.close(); done(); });
      });
    });
  });
  console.log("read", enc, JSON.stringify(text));
}
await readAll("utf8", [0x61, 0xe2, 0x82, 0xac]);
await readAll("utf8", [0x61, 0xe2, 0x82]);
await readAll("base64", [1, 2, 3, 4]);
