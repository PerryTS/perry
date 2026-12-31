// A compression stream piped into the answer: its last chunk comes with the end,
// and the client gets every byte and one end marker.
import http from "node:http";
import net from "node:net";
import { Readable } from "node:stream";
import zlib from "node:zlib";

const line = "a line of text that compresses well\n";
const inputs: Record<string, string[]> = {
  empty: [],
  small: ["hello"],
  parts: ["one ", "two ", "three"],
  // Digits of a fixed sequence: more output than one chunk holds.
  large: Array.from({ length: 200 }, (_, i) => line + Array.from({ length: 300 }, (_, k) => ((i * 7919 + k * 104729) % 99991).toString(36)).join("")),
};
const kinds = {
  gzip: [zlib.createGzip, zlib.gunzipSync],
  br: [zlib.createBrotliCompress, zlib.brotliDecompressSync],
} as const;
let events: string[] = [];
let over = () => {};
const server = http.createServer((req, res) => {
  const [, kind, name] = req.url!.split("/");
  res.on("finish", () => events.push("finish")).on("close", () => { events.push("close"); over(); });
  res.setHeader("Content-Encoding", kind);
  Readable.from(inputs[name], { objectMode: false }).pipe(kinds[kind as "gzip"][0]()).pipe(res);
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const port = (server.address() as net.AddressInfo).port;

/** The joined chunks, and what stands behind the end marker. */
function unchunk(body: Buffer): [Buffer, number] {
  const parts: Buffer[] = [];
  for (let at = 0; ; ) {
    const eol = body.indexOf("\r\n", at);
    const size = parseInt(body.toString("latin1", at, eol), 16);
    if (size === 0) return [Buffer.concat(parts), body.length - eol - 4];
    parts.push(body.subarray(eol + 2, eol + 2 + size));
    at = eol + 2 + size + 2;
  }
}

for (const kind of ["gzip", "br"] as const) {
  for (const [name, input] of Object.entries(inputs)) {
    events = [];
    const closed = new Promise<void>((done) => (over = done));
    const wire = await new Promise<Buffer>((done, fail) => {
      const parts: Buffer[] = [];
      const socket = net.connect(port, "127.0.0.1");
      socket.on("data", (part) => parts.push(part)).on("error", fail).on("end", () => done(Buffer.concat(parts)));
      socket.write(`GET /${kind}/${name} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n`);
    });
    await closed;
    const [packed, rest] = unchunk(wire.subarray(wire.indexOf("\r\n\r\n") + 4));
    const text = kinds[kind][1](packed).toString();
    // A decoder stops at the end of its stream, so it would not see bytes sent twice.
    const alone: Buffer[] = [];
    for await (const part of Readable.from(input, { objectMode: false }).pipe(kinds[kind][0]())) alone.push(part);
    console.log(kind, name, text === input.join(""), text.length, packed.equals(Buffer.concat(alone)), "behind the end", rest, events.join());
  }
}
server.close();
