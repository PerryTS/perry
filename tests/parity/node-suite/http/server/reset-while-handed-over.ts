// A client that resets its connection right after an upgrade request, or after
// bytes that are no request: the socket's error comes after the listener that
// gets the socket, and the server answers the next client.
import http from "node:http";
import net from "node:net";

const bytes: Record<string, string> = {
  malformed: "GARBAGE\r\n\r\n",
  upgrade: "GET / HTTP/1.1\r\nHost: a\r\nConnection: Upgrade\r\nUpgrade: x\r\n\r\n",
  connect: "CONNECT a:1 HTTP/1.1\r\nHost: a\r\n\r\n",
  request: "GET / HTTP/1.1\r\nHost: a\r\n\r\n",
};

const reset = (port: number, text: string) =>
  new Promise<void>((resolve) => {
    const socket = net.connect(port, "127.0.0.1", () => {
      socket.write(text, () => socket.resetAndDestroy());
    });
    socket.on("error", () => {});
    socket.on("close", () => resolve());
  });

for (const heard of [false, true]) {
  const server = http.createServer((_req, res) => res.end("ok"));
  if (heard) {
    const refuse = (_req: any, socket: any) => {
      socket.on("error", () => {});
      socket.end("HTTP/1.1 400 Bad Request\r\n\r\n");
    };
    server.on("upgrade", refuse);
    server.on("connect", refuse);
    server.on("clientError", (_error, socket) => socket.destroy());
  }
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as net.AddressInfo;
  for (const kind of Object.keys(bytes)) {
    for (let i = 0; i < 40; i++) await reset(port, bytes[kind]);
    const answer = await fetch(`http://127.0.0.1:${port}/`);
    console.log(heard ? "listeners" : "no listeners", kind, await answer.text());
  }
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
}
