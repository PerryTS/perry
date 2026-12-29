// A handler that stops reading a request's body and answers: the answer reaches
// the client, although the request is destroyed with half of the body unread.
import http from "node:http";
import net from "node:net";
import { Readable, addAbortSignal } from "node:stream";
import { pipeline } from "node:stream/promises";

const LIMIT = 65536;
type Reader = (req: http.IncomingMessage) => Promise<void>;
const readers: Record<string, Reader> = {
  async loop(req) {
    let n = 0;
    for await (const chunk of req) {
      n += chunk.length;
      if (n > LIMIT) break;
    }
  },
  async thrown(req) {
    let n = 0;
    try {
      for await (const chunk of req) {
        n += chunk.length;
        if (n > LIMIT) throw new Error("too large");
      }
    } catch (error) {
      console.log("thrown", (error as Error).message);
    }
  },
  async web(req) {
    const reader = Readable.toWeb(req).getReader();
    let n = 0;
    while (n <= LIMIT) {
      const { done, value } = await reader.read();
      if (done) break;
      n += value.length;
    }
    await reader.cancel();
  },
  async webReason(req) {
    const reader = Readable.toWeb(req).getReader();
    await reader.read();
    await reader.cancel(new Error("enough"));
  },
  async signal(req) {
    const controller = new AbortController();
    addAbortSignal(controller.signal, req);
    await new Promise<void>((resolve) => {
      req.once("error", () => resolve());
      req.once("data", () => controller.abort());
    });
  },
  async piped(req) {
    let n = 0;
    try {
      await pipeline(req, async (source) => {
        for await (const chunk of source) {
          n += chunk.length;
          if (n > LIMIT) throw new Error("too large");
        }
      });
    } catch (error) {
      console.log("piped", (error as Error).message);
    }
  },
};

const server = http.createServer(async (req, res) => {
  const name = req.url!.slice(1);
  req.on("error", () => {});
  await readers[name](req);
  console.log(name, "destroyed", req.destroyed, "aborted", req.aborted, "socket", req.socket == null, "errored", (req.errored as Error | null)?.name);
  res.statusCode = 413;
  res.setHeader("connection", "close");
  res.end(JSON.stringify({ error: "too large" }));
});

function upload(port: number, name: string): Promise<string> {
  return new Promise((resolve) => {
    let answer = "";
    const socket = net.connect(port, "127.0.0.1", () => {
      socket.write(`POST /${name} HTTP/1.1\r\nHost: x\r\nContent-Length: 200000\r\n\r\n`);
      socket.write(Buffer.alloc(100000, 97));
    });
    socket.on("data", (chunk) => (answer += chunk.toString("latin1")));
    socket.on("error", () => {});
    socket.on("close", () => resolve(answer));
  });
}

server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as net.AddressInfo;
  for (const name of Object.keys(readers)) {
    const answer = await upload(port, name);
    console.log(name, JSON.stringify(answer.split("\r\n")[0]), answer.split("\r\n\r\n")[1]);
  }
  server.close();
});
