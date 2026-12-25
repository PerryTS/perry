// The server answers before the body is over, and closes or keeps the connection.
import http from "node:http";
import net from "node:net";

const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
for (const connection of ["close", "keep-alive"]) {
  const server = net.createServer((socket) => {
    socket.on("error", () => {});
    socket.once("data", () => {
      socket.write(`HTTP/1.1 413 No\r\nContent-Length: 2\r\nConnection: ${connection}\r\n\r\nno`);
      if (connection === "close") socket.end();
    });
  });
  await new Promise<void>((ready) => server.listen(0, "127.0.0.1", ready));
  const log: string[] = [];
  const agent = new http.Agent({ keepAlive: true });
  const request = http.request({
    host: "127.0.0.1",
    port: (server.address() as any).port,
    method: "POST",
    agent,
  });
  for (const event of ["error", "close", "finish"]) request.on(event, () => log.push(event));
  request.on("response", (response) => {
    log.push(`response ${response.statusCode}`);
    response.on("data", (data) => log.push(String(data)));
    response.on("end", () => log.push("end"));
  });
  request.write("a");
  await wait(80);
  log.push("write");
  request.write("b", () => log.push("written"));
  request.end(() => log.push("ended"));
  await wait(80);
  console.log(connection, log.join(", "));
  agent.destroy();
  server.close();
}
