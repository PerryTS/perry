// A request made in a timer callback emits 'socket' before its socket can
// connect, also while the program waits in a top-level await. A listener added
// there for 'connect' always runs.
import * as http from "node:http";

setTimeout(() => {
  console.log("HANG");
  process.exit(1);
}, 20_000).unref();
const server = http.createServer((_req, res) => setTimeout(() => res.end("x"), 20));
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as any).port;

async function rounds(count: number) {
  let connected = 0;
  let late = 0;
  for (let i = 0; i < count; i++) {
    await new Promise<void>((done) => {
      const req = http.get({ host: "127.0.0.1", port, agent: false });
      req.on("socket", (socket) => {
        if (!socket.connecting) late++;
        socket.once("connect", () => {
          connected++;
          req.destroy();
        });
      });
      req.on("response", (res) => res.resume());
      req.on("error", (error: any) => error.code === "ECONNRESET" || console.log(error.message));
      req.on("close", () => done());
    });
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  return `connected ${connected}, already connected ${late}`;
}

console.log("top-level await:", await rounds(60));
rounds(10).then((text) => {
  console.log("event loop:", text);
  server.closeAllConnections();
  server.close();
});
