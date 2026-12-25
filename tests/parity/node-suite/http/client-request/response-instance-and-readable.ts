// A client's response is an `http.IncomingMessage`, and a body that comes with
// its head is one 'readable'.
import http from "node:http";

const server = http.createServer((_request, response) => response.end("answer"));
await new Promise<void>((ready) => server.listen(0, "127.0.0.1", ready));
const port = (server.address() as any).port;
const request = http.get({ port, host: "127.0.0.1", agent: false }, (response) => {
  console.log(response instanceof http.IncomingMessage, request instanceof http.ClientRequest);
  console.log(Object.getPrototypeOf(response) === http.IncomingMessage.prototype);
  response.on("readable", () => {
    const chunk = response.read();
    console.log("readable", chunk === null ? null : String(chunk));
    while (response.read() !== null);
  });
  response.on("end", () => {
    console.log("end");
    server.close();
  });
});
