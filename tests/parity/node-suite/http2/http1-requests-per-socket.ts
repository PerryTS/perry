// The HTTP/1 connections of an `allowHTTP1` server follow its
// `maxRequestsPerSocket`: a request past it gets 503 and `'dropRequest'`, and
// the connection stays open.
import http from "node:http";
import http2 from "node:http2";
import { readFileSync } from "node:fs";
import tls from "node:tls";

const fixtures = "tests/parity/node-suite/tls/fixtures";
const key = readFileSync(`${fixtures}/localhost-key.pem`);
const cert = readFileSync(`${fixtures}/localhost-cert.pem`);

const run = (limit: number, pipelined: boolean) =>
  new Promise<void>((done) => {
    const server: any = http2.createSecureServer({ key, cert, allowHTTP1: true }, (request, response) => {
      console.log("request", request.url);
      response.end("ok");
    });
    server.maxRequestsPerSocket = limit;
    server.keepAliveTimeout = 7000;
    server.on("dropRequest", (request: any, socket: any) =>
      console.log("dropRequest", request.url, request.socket === socket));
    server.listen(0, "127.0.0.1", () => {
      const paths = ["/1", "/2", "/3", "/4"].map((path) => `GET ${path} HTTP/1.1\r\nHost: a\r\n\r\n`);
      const socket = tls.connect({
        port: server.address().port,
        host: "127.0.0.1",
        rejectUnauthorized: false,
        ALPNProtocols: ["http/1.1"],
      }, () => socket.write(pipelined ? paths.join("") : paths.shift()!));
      let text = "";
      let ended = false;
      let answers = 0;
      socket.on("end", () => ended = true);
      socket.on("data", (chunk) => {
        text += chunk;
        const seen = text.split("HTTP/1.1 ").length - 1;
        if (!pipelined && seen > answers && paths.length) setTimeout(() => socket.write(paths.shift()!), 5);
        answers = seen;
        if (seen < 4) return;
        setTimeout(() => {
          const lines = text.split("\r\n").filter((line) => /HTTP|^Conn|^Keep/.test(line));
          console.log(limit, pipelined, ended, lines.join(" | "));
          socket.destroy();
          server.close(() => done());
        }, 20);
      });
    });
  });
for (const pipelined of [false, true]) {
  for (const limit of [1, 2, 0]) await run(limit, pipelined);
}

// A replaced method that throws on the 503 is an uncaught exception.
for (const name of ["writeHead", "end"]) {
  await new Promise<void>((done) => {
    const prototype: any = http.ServerResponse.prototype;
    const own = prototype[name];
    const server: any = http2.createSecureServer({ key, cert, allowHTTP1: true }, (_, response) => response.end("ok"));
    server.maxRequestsPerSocket = 1;
    server.on("dropRequest", () => prototype[name] = () => { throw new Error("mine"); });
    server.listen(0, "127.0.0.1", () => {
      const socket = tls.connect({
        port: server.address().port,
        host: "127.0.0.1",
        rejectUnauthorized: false,
        ALPNProtocols: ["http/1.1"],
      }, () => socket.write("GET / HTTP/1.1\r\nHost: a\r\n\r\n".repeat(2)));
      socket.resume();
      process.once("uncaughtException", (error) => {
        console.log(name, "uncaught", error.message);
        prototype[name] = own;
        socket.destroy();
        server.close(() => done());
      });
    });
  });
}
