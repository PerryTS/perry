// `req.signal` in a program that never names the class of its controller.
import { createServer, get } from "node:http";

const server = createServer((request: any, response) => {
  const { signal } = request;
  console.log(typeof signal, signal.aborted, signal === request.signal, typeof signal.addEventListener);
  response.end("ok");
});
server.listen(0, "127.0.0.1", () => {
  get({ port: (server.address() as any).port, host: "127.0.0.1", agent: false }, (response) => {
    response.resume();
    response.on("end", () => server.close(() => console.log("closed")));
  });
});
