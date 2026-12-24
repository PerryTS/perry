// A client gets each piece of a response when it comes, in the way it reads.
import * as http2 from "node:http2";

const server = http2.createServer();
let next: (() => void) | undefined;
server.on("stream", (stream, headers) => {
  if (headers[":path"] === "/empty") return stream.respond({ ":status": 204 }, { endStream: true });
  stream.respond({ ":status": 200 });
  stream.write(Buffer.from("one €").subarray(0, 5));
  next = () => stream.end(Buffer.from("€ two").subarray(1));
});

server.listen(0, "127.0.0.1", async () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  const get = (path: string, read: (req: http2.ClientHttp2Stream) => void) =>
    new Promise<void>((resolve) => {
      const req = client.request({ ":path": path });
      req.on("response", (headers, flags) => console.log("response", headers[":status"], flags));
      req.on("end", () => console.log("end"));
      req.on("close", () => { console.log("close", req.rstCode, req.closed, req.destroyed); resolve(); });
      read(req);
    });

  await get("/", (req) => {
    req.on("data", (chunk) => { console.log("data", chunk.length); next?.(); next = undefined; });
  });
  await get("/", (req) => {
    req.setEncoding("utf8");
    req.on("data", (chunk) => { console.log("text", JSON.stringify(chunk)); next?.(); next = undefined; });
  });
  await get("/", (req) => {
    req.on("readable", () => {
      let chunk;
      while ((chunk = req.read()) !== null) { console.log("read", chunk.length); next?.(); next = undefined; }
    });
  });
  await get("/", async (req) => {
    for await (const chunk of req) { console.log("iterated", chunk.length); next?.(); next = undefined; }
  });
  await get("/", (req) => {
    req.once("response", () => { req.resume(); setTimeout(() => next?.(), 5); });
  });
  await get("/empty", (req) => { req.resume(); });
  client.close();
  server.close();
});
