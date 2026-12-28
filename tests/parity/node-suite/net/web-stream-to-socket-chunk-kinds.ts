import net from "node:net";
import { Readable, Writable } from "node:stream";
import { pipeline } from "node:stream/promises";

// A socket sends every string and view it is given, and refuses any other
// chunk; the peer then sees no end behind a part of the bytes.
const seen: string[] = [];
const server = net.createServer({ allowHalfOpen: true }, (s) => {
  let text = "";
  s.on("data", (d) => (text += d));
  s.on("end", () => { seen.push(`end after ${text}`); s.end(); });
  s.on("error", () => {});
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const port = (server.address() as any).port;
const wait = () => new Promise((done) => setTimeout(done, 20));
const bytes = new TextEncoder().encode("two");
const kinds: [string, any][] = [
  ["string", "two"],
  ["Uint8Array", bytes],
  ["DataView", new DataView(bytes.buffer)],
  ["Uint16Array", new Uint16Array([0x4141])],
  ["number", 5],
  ["object", { a: 1 }],
];
const web = (chunk: any) =>
  new ReadableStream({
    start(controller) {
      for (const part of ["one", chunk, "three"]) controller.enqueue(part);
      controller.close();
    },
  });
const ways: [string, (s: net.Socket, chunk: any) => Promise<unknown>][] = [
  ["pipeTo(Writable.toWeb(socket))", (s, chunk) => web(chunk).pipeTo(Writable.toWeb(s) as any)],
  ["pipeline(Readable.fromWeb)", (s, chunk) => pipeline(Readable.fromWeb(web(chunk) as any), s)],
  ["pipeline(generator)", (s, chunk) => pipeline(async function* () { yield "one"; yield chunk; yield "three"; }, s)],
  ["write", async (s, chunk) => { s.write("one"); s.write(chunk); s.end("three"); }],
];
for (const [way, send] of ways) {
  for (const [name, chunk] of kinds) {
    const socket = net.connect(port, "127.0.0.1");
    socket.on("error", () => {});
    socket.resume();
    let outcome = "sent";
    try {
      await send(socket, chunk);
      await wait();
    } catch (e: any) {
      outcome = e.code;
      socket.destroy();
      await wait();
    }
    // An end after a refused chunk is the program's own destroy().
    console.log(way, name, "->", outcome, outcome === "sent" ? seen.splice(0) : (seen.splice(0), ""));
    socket.destroy();
  }
}
server.close();
