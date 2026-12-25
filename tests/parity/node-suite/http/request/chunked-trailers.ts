// The trailers of a chunked request are on `trailers` and `rawTrailers` by its
// `'end'`, and only on the request they came with.
import http from "node:http";
import net from "node:net";

const server = http.createServer((request, response) => {
  const early = request.trailers;
  request.resume();
  request.on("end", () => {
    console.log(request.url, request.trailers, request.rawTrailers, request.trailers === early);
    console.log(request.trailersDistinct, request.headers["x-t"], request.complete);
    response.end();
  });
});
const send = (port: number, parts: string[]) =>
  new Promise<void>((done) => {
    const socket = net.connect(port, "127.0.0.1");
    socket.resume();
    socket.on("end", done);
    const next = () => {
      const part = parts.shift();
      if (part === undefined) return;
      socket.write(Buffer.from(part, "latin1"));
      setTimeout(next, 20);
    };
    next();
  });
const head = (url: string, more = "") =>
  `POST ${url} HTTP/1.1\r\nHost: a\r\n${more}Transfer-Encoding: chunked\r\n\r\n`;
server.listen(0, "127.0.0.1", async () => {
  const port = (server.address() as any).port;
  const close = "Connection: close\r\n";
  await send(port, [`${head("/whole", close)}4\r\nbody\r\n0\r\nX-T: 1\r\nx-t: 2\r\nX-U: \r\n\r\n`]);
  await send(port, [`${head("/apart", close)}4\r\nbody\r\n`, "0\r\nX-T: ", "1\r\n\r\n"]);
  await send(port, [`${head("/empty", close)}0\r\nX-T: 1\r\n\r\n`]);
  await send(port, [`${head("/first")}0\r\nX-T: 1\r\n\r\n${head("/second", close)}0\r\n\r\n`]);
  await send(port, [`${head("/latin1", close)}0\r\nX-T: caf\xe9\r\nX-U: caf\xc3\xa9\r\n\r\n`]);
  server.close();
});
