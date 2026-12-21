// A server request is handed to its handler once the head is parsed, and the body reaches
// `req` as it arrives: a handler can refuse a declared length before the body is sent, a body
// sent in parts arrives in parts, an unread body is drained so the connection serves the next
// request, and a handler that reads late still receives every byte.
import { createServer } from "node:http";
import { connect, type Socket } from "node:net";

let partArrived = () => {};

const server = createServer(async (req, res) => {
  const declared = Number(req.headers["content-length"] ?? 0);
  if (req.url === "/limit" && declared > 1000) {
    console.log(`limit: handler ran, complete=${req.complete}`);
    res.writeHead(413, { "content-length": "0" });
    res.end();
    return;
  }
  if (req.url === "/parts") {
    let total = 0;
    req.on("data", (c: Buffer) => { total += c.length; partArrived(); });
    req.on("end", () => res.end(`parts=${total}`));
    return;
  }
  if (req.url === "/late") {
    await new Promise((r) => setTimeout(r, 50));
    let total = 0;
    for await (const c of req) total += (c as Buffer).length;
    res.end(`late=${total}`);
    return;
  }
  if (req.url === "/readable") {
    // The first part fills the buffer before anything is read.
    let total = 0;
    let open = false;
    const drain = () => { for (let c; (c = req.read()) !== null;) total += c.length; };
    req.on("readable", () => { if (open) drain(); });
    req.on("end", () => res.end(`readable=${total}`));
    setTimeout(() => { open = true; drain(); }, 50);
    return;
  }
  let total = 0;
  for await (const c of req) total += (c as Buffer).length;
  res.end(`echo=${total}`);
});

function responses(socket: Socket, count: number): Promise<string[]> {
  return new Promise((resolve) => {
    let text = "";
    const out: string[] = [];
    socket.setEncoding("latin1");
    socket.on("data", (d: string) => {
      text += d;
      for (;;) {
        const end = text.indexOf("\r\n\r\n");
        if (end < 0) break;
        const length = Number(/content-length: *(\d+)/i.exec(text.slice(0, end))?.[1] ?? 0);
        if (text.length < end + 4 + length) break;
        out.push(`${text.slice(9, 12)} ${text.slice(end + 4, end + 4 + length)}`.trim());
        text = text.slice(end + 4 + length);
      }
      if (out.length >= count) resolve(out);
    });
  });
}

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

server.listen(0, "127.0.0.1", async () => {
  const port = (server.address() as { port: number }).port;
  const open = () => new Promise<Socket>((r) => { const s = connect(port, "127.0.0.1", () => r(s)); });

  // Declares 100000 bytes and sends two: the handler answers without waiting for the rest.
  let s = await open();
  let got = responses(s, 1);
  s.write("POST /limit HTTP/1.1\r\nHost: x\r\nContent-Length: 100000\r\n\r\nab");
  console.log(`limit: ${(await got)[0]}`);
  s.destroy();

  // The second part is sent only after the handler has received the first.
  s = await open();
  got = responses(s, 1);
  const first = new Promise<void>((r) => { partArrived = r; });
  s.write("POST /parts HTTP/1.1\r\nHost: x\r\nContent-Length: 11\r\n\r\nhello");
  await first;
  s.write(" world");
  console.log(`parts: ${(await got)[0]}`);
  s.destroy();

  // A refused body is sent in full anyway; the same connection then serves another request.
  s = await open();
  got = responses(s, 2);
  s.write(`POST /limit HTTP/1.1\r\nHost: x\r\nContent-Length: 200000\r\n\r\n${"x".repeat(200000)}`);
  s.write("POST /echo HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\nabc");
  console.log(`keep-alive: ${(await got).join(" | ")}`);
  s.destroy();

  // 1 MB that the handler starts reading 50 ms later.
  s = await open();
  got = responses(s, 1);
  s.write(`POST /late HTTP/1.1\r\nHost: x\r\nContent-Length: 1048576\r\n\r\n`);
  s.write(Buffer.alloc(1048576, 0x61));
  console.log(`late: ${(await got)[0]}`);
  s.destroy();

  // 1 MB whose reader listens for 'readable' but reads only once the buffer is full.
  s = await open();
  got = responses(s, 1);
  s.write(`POST /readable HTTP/1.1\r\nHost: x\r\nContent-Length: 1048576\r\n\r\n${"a".repeat(70000)}`);
  await wait(20);
  s.write(Buffer.alloc(1048576 - 70000, 0x61));
  console.log(`readable: ${(await got)[0]}`);
  s.destroy();

  // Chunked transfer coding, three chunks 20 ms apart.
  s = await open();
  got = responses(s, 1);
  s.write("POST /echo HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n");
  for (const part of ["one", "two", "three"]) {
    s.write(`${part.length.toString(16)}\r\n${part}\r\n`);
    await wait(20);
  }
  s.write("0\r\n\r\n");
  console.log(`chunked: ${(await got)[0]}`);
  s.destroy();

  server.close();
});
