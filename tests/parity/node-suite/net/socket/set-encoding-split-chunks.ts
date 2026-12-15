import net from "node:net";
// Each write is its own packet; the peer waits between them.
async function run(label: string, enc: any, parts: number[][], opts: { read?: boolean; size?: number } = {}) {
  const out: string[] = [];
  await new Promise<void>((done) => {
    const server = net.createServer(async (s) => {
      s.setNoDelay(true);
      for (const p of parts) { s.write(Buffer.from(p)); await new Promise((r) => setTimeout(r, 60)); }
      s.end();
    });
    server.listen(0, () => {
      const c = net.connect((server.address() as net.AddressInfo).port);
      try { c.setEncoding(enc); } catch (e: any) { out.push(e.code, e.message); c.destroy(); server.close(); return done(); }
      out.push("enc=" + c.readableEncoding);
      if (opts.read) c.on("readable", () => { let d: any; while ((d = c.read(opts.size)) !== null) out.push(d); });
      else c.on("data", (d: any) => out.push(d));
      c.on("end", () => { out.push("end"); server.close(); done(); });
    });
  });
  console.log(label, JSON.stringify(out));
}
const euro = [[0x61, 0xe2], [0x82], [0xac, 0x62]];
await run("utf8 split", "utf8", euro);
await run("utf8 truncated", "utf8", [[0x61, 0xe2, 0x82]]);
await run("UTF-8 alias", "UTF-8", euro);
await run("base64", "base64", [[251, 255, 254, 255], [239, 195]]);
await run("base64 tail", "base64", [[1], [2]]);
await run("base64url", "base64url", [[251, 255, 254, 255], [239]]);
await run("hex", "hex", [[1, 255], [2]]);
await run("latin1", "latin1", [[251, 233]]);
await run("binary", "binary", [[251, 233]]);
await run("ascii", "ascii", [[251, 97]]);
await run("utf16le split", "utf16le", [[0x3d, 0xd8], [0x4d, 0xdc], [0x61], [0x00]]);
await run("utf16le odd", "utf16le", [[0x61, 0x00, 0x62]]);
await run("utf16le lone", "utf16le", [[0x61, 0x00, 0x3d, 0xd8]]);
await run("ucs2", "ucs2", [[0x61, 0x00]]);
await run("undefined", undefined, euro);
await run("null", null, euro);
await run("unknown", "nope", euro);
await run("read()", "utf8", euro, { read: true });
await run("read() truncated", "utf8", [[0x61, 0xe2, 0x82]], { read: true });
await run("read(1)", "utf8", euro, { read: true, size: 1 });
await run("read(1) buffered", "utf8", [[0x61, 0xe2, 0x82, 0xac, 0x62]], { read: true, size: 1 });
await run("read(2) buffered", "utf8", [[0x61, 0xe2, 0x82, 0xac, 0x62]], { read: true, size: 2 });
await run("read(1) truncated", "utf8", [[0x61, 0xe2, 0x82]], { read: true, size: 1 });

// EOF arrives while the socket is paused inside a character.
const server = net.createServer((s) => { s.end(Buffer.from([0x61, 0xe2, 0x82])); });
server.listen(0, () => {
  const c = net.connect((server.address() as net.AddressInfo).port);
  c.setEncoding("utf8");
  c.on("data", (d: any) => {
    console.log("paused", JSON.stringify(d));
    c.pause();
    setTimeout(() => c.resume(), 100);
  });
  c.on("end", () => { console.log("paused end"); server.close(); });
});
