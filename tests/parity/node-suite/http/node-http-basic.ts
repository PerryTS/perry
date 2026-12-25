// The idiomatic `node:http` server shape (#577): `req.method` / `req.url`,
// `res.statusCode = N`, `res.setHeader(...)` and `res.end(...)`.

import { createServer } from "node:http";

const server = createServer((req: any, res: any) => {
  const method = req.method;
  const url = req.url;
  console.log("[node:http test] " + method + " " + url);

  if (url === "/health") {
    res.statusCode = 200;
    res.setHeader("Content-Type", "application/json");
    res.end('{"ok":true,"path":"/health"}');
    return;
  }
  if (url === "/echo-method") {
    res.statusCode = 200;
    res.setHeader("Content-Type", "text/plain");
    res.end(method);
    return;
  }
  res.statusCode = 404;
  res.setHeader("Content-Type", "text/plain");
  res.end("not found");
});

server.listen(0, "127.0.0.1", async () => {
  const base = "http://127.0.0.1:" + (server.address() as any).port;
  for (const [method, path] of [["GET", "/health"], ["PUT", "/echo-method"], ["GET", "/missing"]]) {
    const res = await fetch(base + path, { method, headers: { connection: "close" } });
    console.log(res.status, res.headers.get("content-type"), await res.text());
  }
  server.close(() => console.log("closed"));
});
