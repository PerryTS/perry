// A CONNECT or a claimed upgrade needs no `Host`; any other HTTP/1.1 request
// without one is refused.
import http from "node:http";
import net from "node:net";

const server = http.createServer((request, response) => {
  console.log("request", request.url);
  response.end("plain");
});
const take = (event: string, answer: string) => (request: any, socket: any, head: any) => {
  console.log(event, request.method, request.url, request.rawHeaders, String(head));
  socket.end(answer);
};
server.on("connect", take("connect", "HTTP/1.1 200 OK\r\n\r\n"));
const send = (text: string) =>
  new Promise<void>((done) => {
    const socket = net.connect((server.address() as any).port, "127.0.0.1");
    let answer = "";
    socket.on("data", (chunk) => answer += chunk);
    socket.on("end", () => {
      console.log(answer.split("\r\n")[0]);
      done();
    });
    socket.write(text);
  });
const upgrade = "GET /up HTTP/1.1\r\nConnection: upgrade\r\nX-A: b\r\nUpgrade: x\r\n\r\n";
server.listen(0, "127.0.0.1", async () => {
  await send("CONNECT a:1 HTTP/1.1\r\n\r\nhi");
  await send("CONNECT a:1 HTTP/1.1\r\nX-A: b\r\n\r\n");
  await send("\r\nCONNECT a:1 HTTP/1.1\r\n\r\n");
  await send("GET / HTTP/1.1\r\n\r\n");
  await send(upgrade);
  server.on("upgrade", take("upgrade", "HTTP/1.1 101 S\r\n\r\n"));
  await send(upgrade);
  server.close();
});
