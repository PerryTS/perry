// The last chunk and the end marker of a streamed answer: the framing on the
// wire, the trailers, and the order of the callbacks and events around it.
import http from "node:http";
import net from "node:net";

const big = "x".repeat(300_000);
type Handler = (res: http.ServerResponse, note: (text: string) => void) => void;
const cases: Record<string, Handler> = {
  "write, end": (res) => { res.write("abc"); res.end(); },
  "write, end with a chunk": (res) => { res.write("abc"); res.end("def"); },
  "flushed head, end with a chunk": (res) => { res.flushHeaders(); res.end("def"); },
  "flushed head, end": (res) => { res.flushHeaders(); res.end(); },
  "write, end with an empty chunk": (res) => { res.write("abc"); res.end(""); },
  "end in a later turn": (res) => { res.write("abc"); setImmediate(() => res.end("def")); },
  "write and end in a later turn": (res) => { res.write("abc"); setImmediate(() => { res.write("def"); res.end(); }); },
  "three turns": (res) => {
    res.write("a");
    setImmediate(() => { res.write("b"); setImmediate(() => { res.write("c"); res.end("d"); }); });
  },
  "corked by the program": (res) => { res.cork(); res.write("a"); res.write("b"); res.end("c"); },
  "uncorked by the program": (res) => { res.cork(); res.write("a"); res.uncork(); res.write("b"); res.end("c"); },
  "bytes": (res) => { res.write(Buffer.from([0, 255, 13, 10])); res.end(Buffer.from([13, 10, 48])); },
  "trailers": (res) => { res.setHeader("Trailer", "X-T"); res.write("abc"); res.addTrailers({ "X-T": "caf\u00e9" }); res.end("def"); },
  "trailers without a last chunk": (res) => { res.setHeader("Trailer", "X-T"); res.write("abc"); setImmediate(() => { res.addTrailers({ "X-T": "1" }); res.end(); }); },
  "declared length": (res) => { res.setHeader("Content-Length", 6); res.write("abc"); res.end("def"); },
  "declared length, later": (res) => { res.setHeader("Content-Length", 6); res.write("abc"); setImmediate(() => res.end("def")); },
  "204": (res) => { res.statusCode = 204; res.write("abc"); res.end("def"); },
  "304": (res) => { res.statusCode = 304; res.write("abc"); res.end("def"); },
  "large parts": (res) => { res.write(big); setImmediate(() => res.end(big)); },
  "after a drain": (res, note) => {
    const more = res.write(big);
    note(`more ${more}`);
    res.once("drain", () => { note("drain"); res.end("last"); });
  },
  "callbacks": (res, note) => {
    res.write("a", () => note("write 1"));
    res.write("b", () => note("write 2"));
    process.nextTick(() => note("tick"));
    res.end("c", () => note("end"));
    note(`ended ${res.writableEnded}`);
  },
  "callbacks in a later turn": (res, note) => {
    res.write("a", () => note("write 1"));
    setImmediate(() => { res.write("b", () => note("write 2")); res.end("c", () => note("end")); note("after end"); });
  },
};

let notes: string[] = [];
let over = () => {};
const server = http.createServer((req, res) => {
  const note = (text: string) => notes.push(text);
  res.on("finish", () => note("finish"));
  res.on("close", () => { note("close"); over(); });
  cases[decodeURIComponent(req.url!.slice(1))](res, note);
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const port = (server.address() as net.AddressInfo).port;

/** The answers of `requests`, sent at once; the last one closes. */
function ask(...requests: [method: string, name: string][]): Promise<string> {
  return new Promise((done, fail) => {
    const socket = net.connect(port, "127.0.0.1");
    const parts: Buffer[] = [];
    socket.on("data", (part) => parts.push(part)).on("error", fail);
    socket.on("end", () => {
      const text = Buffer.concat(parts).toString("latin1");
      // The heads are not the subject here.
      const plain = text.replace(/HTTP\/1\.1 (\d+) [^]*?\r\n\r\n/g, (head, status) =>
        `[${status}${/chunked/i.test(head) ? " chunked" : ""}${/content-length/i.test(head) ? " length" : ""}]`);
      done(JSON.stringify(plain.replace(/x{100,}/g, (run) => `<${run.length}>`)));
    });
    socket.write(requests.map(([method, name], i) =>
      `${method} /${encodeURIComponent(name)} HTTP/1.1\r\nHost: a\r\n${i === requests.length - 1 ? "Connection: close\r\n" : ""}\r\n`).join(""));
  });
}

for (const name of Object.keys(cases)) {
  notes = [];
  const closed = new Promise<void>((done) => (over = done));
  const wire = await ask(["GET", name]);
  await closed;
  console.log(name, wire, notes.join());
}
over = () => {};
console.log("HEAD", await ask(["HEAD", "write, end with a chunk"]));
console.log("pipelined", await ask(
  ["GET", "write, end with a chunk"], ["GET", "end in a later turn"], ["HEAD", "write, end"], ["GET", "trailers without a last chunk"], ["GET", "write, end"],
));
console.log("HTTP/1.0", await new Promise((done) => {
  const socket = net.connect(port, "127.0.0.1");
  let text = "";
  socket.on("data", (part) => (text += part)).on("end", () => done(JSON.stringify(text.slice(text.indexOf("\r\n\r\n") + 4))));
  socket.write(`GET /${encodeURIComponent("write, end with a chunk")} HTTP/1.0\r\n\r\n`);
}));
server.close();
