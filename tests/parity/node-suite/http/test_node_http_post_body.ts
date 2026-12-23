// A request body collected with req.on('data') and req.on('end'), the way
// Express body parsers do, in one write and in chunks.

import { createServer, request } from "node:http";

const server = createServer((req: any, res: any) => {
  const method = req.method;
  const url = req.url;

  if (method === "POST" && url === "/echo") {
    let chunks: string[] = [];
    req.on("data", (chunk: string) => {
      chunks.push(chunk);
    });
    req.on("end", () => {
      const body = chunks.join("");
      res.statusCode = 200;
      res.setHeader("Content-Type", "text/plain");
      res.setHeader("X-Body-Bytes", String(body.length));
      res.end("got:" + body);
    });
    return;
  }

  res.statusCode = 405;
  res.end("method not allowed");
});

const send = (method: string, path: string, chunks: string[]) =>
  new Promise<void>((done) => {
    const req = request(
      { port: (server.address() as any).port, host: "127.0.0.1", method, path, agent: false },
      (res) => {
        let text = "";
        res.setEncoding("utf8");
        res.on("data", (chunk) => (text += chunk));
        res.on("end", () => {
          console.log(method, path, res.statusCode, res.headers["x-body-bytes"], text);
          done();
        });
      });
    for (const chunk of chunks) req.write(chunk);
    req.end();
  });

server.listen(0, "127.0.0.1", async () => {
  await send("POST", "/echo", ["hello"]);
  await send("POST", "/echo", ["one,", "two,", "three"]);
  await send("POST", "/echo", []);
  await send("GET", "/echo", []);
  server.close(() => console.log("closed"));
});
