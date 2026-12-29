// What `end()` does with every kind of body, encoding and declared length,
// after a head that declares the length and after one that does not.
import * as http from "node:http";
import * as net from "node:net";

type End = (res: http.ServerResponse) => void;
// When `finish` comes between the two requests depends on the peer's reading.
let notes: string[] = [];
const note = (...what: unknown[]) => notes.push(what.join(" "));
const bytes = Buffer.from("h\u00e9llo w\u00f6rld");
const long = Buffer.alloc(100_000, "0123456789");
const cases: Record<string, [number, End]> = {
  text: [13, (res) => res.end("h\u00e9llo w\u00f6rld")],
  "text utf8": [13, (res) => res.end("h\u00e9llo w\u00f6rld", "utf8")],
  "text latin1": [11, (res) => res.end("h\u00e9llo w\u00f6rld", "latin1")],
  // As long as in UTF-8, in other bytes.
  "text utf16le": [6, (res) => res.end("\u00e9\u00f6\u00fc", "utf16le")],
  "text hex": [3, (res) => res.end("616263", "hex")],
  "text base64": [3, (res) => res.end("YWJj", "base64")],
  "text short": [2, (res) => res.end("ab")],
  "text long": [100_000, (res) => res.end(long.toString())],
  buffer: [13, (res) => res.end(bytes)],
  "buffer with encoding": [13, (res) => res.end(bytes, "hex")],
  "buffer long": [100_000, (res) => res.end(long)],
  "buffer view": [50_000, (res) => res.end(long.subarray(7, 50_007))],
  "buffer empty": [0, (res) => res.end(Buffer.alloc(0))],
  "uint8array view": [3, (res) => res.end(new Uint8Array([97, 98, 99, 100, 101]).subarray(1, 4))],
  "empty text": [0, (res) => res.end("")],
  nothing: [0, (res) => res.end()],
  callback: [3, (res) => res.end("abc", () => note("  callback", res.writableFinished))],
  "encoding and callback": [
    3,
    (res) => res.end(Buffer.from("abc"), "utf8", () => note("  callback", res.writableFinished)),
  ],
  "strict too short": [
    5,
    (res) => {
      res.strictContentLength = true;
      try {
        res.end(Buffer.from("abc"));
      } catch (error) {
        note("  strict", (error as NodeJS.ErrnoException).code);
        res.end("abcde");
      }
    },
  ],
  "strict right": [
    3,
    (res) => {
      res.strictContentLength = true;
      res.end(Buffer.from("abc"));
    },
  ],
  "a view that is no body": [
    4,
    (res) => {
      try {
        res.end(new DataView(new ArrayBuffer(4)) as never);
      } catch (error) {
        note("  refused", (error as NodeJS.ErrnoException).code);
        res.end("abcd");
      }
    },
  ],
  "a number": [
    1,
    (res) => {
      try {
        res.end(5 as never);
      } catch (error) {
        note("  refused", (error as NodeJS.ErrnoException).code);
        res.end("5");
      }
    },
  ],
};

let current: End = () => {};
let head: (res: http.ServerResponse) => void = () => {};
const server = http.createServer((_req, res) => {
  res.on("finish", () => note("  finish", res.writableEnded, res.headersSent));
  head(res);
  current(res);
  note("  after", res.writableEnded, res.finished);
});

/** Whether `all` holds a whole answer. */
function complete(all: string): boolean {
  const end = all.indexOf("\r\n\r\n") + 4;
  if (end < 4) return false;
  const length = /content-length: (\d+)/i.exec(all.slice(0, end));
  return length === null ? all.endsWith("0\r\n\r\n") : all.length >= end + Number(length[1]);
}

/** Two requests on one connection, the second after the first is answered. */
function ask(port: number): Promise<string> {
  return new Promise((resolve, reject) => {
    const socket = net.connect(port, "127.0.0.1", () => socket.write("GET / HTTP/1.1\r\nHost: x\r\n\r\n"));
    let all = "";
    let asked = false;
    socket.on("data", (part: Buffer) => {
      all += part.toString("latin1");
      if (asked || !complete(all)) return;
      asked = true;
      setImmediate(() => socket.write("GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"));
    });
    socket.on("error", reject);
    socket.on("end", () => {
      // The order of the fields is not the subject here.
      const sorted = all.replace(/HTTP\/1\.1 200 OK\r\n([^]*?)\r\n\r\n/g, (_, fields: string) =>
        `[${fields.split("\r\n").sort().join("|")}]`,
      );
      const seen = sorted.replace(/Date: [^|\]]*/g, "Date: x").replace(/(0123456789){20,}/g, (m) => `<${m.length}>`);
      resolve(JSON.stringify(seen));
    });
  });
}

server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as net.AddressInfo;
  for (const [name, [length, end]] of Object.entries(cases)) {
    for (const declared of [true, false]) {
      console.log(name, declared ? "declared" : "open");
      head = declared
        ? (res) => res.writeHead(200, { "Content-Type": "text/plain", "Content-Length": length })
        : () => {};
      current = end;
      notes = [];
      const seen = await ask(port);
      console.log(notes.sort().join("\n"));
      console.log(seen);
    }
  }
  server.close();
});
