import * as net from "node:net";

// Every accepted socket leaves the server's list while the heap is churning.
const total = 200;
const sockets: any[] = [];
let kept: any[] = [];
let socketCloses = 0;

function churn(seed: number) {
  for (let i = 0; i < 2000; i++) {
    kept.push({ seed, i, text: "item " + seed + ":" + i, list: [i, seed, {}] });
    if (kept.length > 5000) kept = kept.slice(4000);
  }
}

const server = net.createServer(socket => {
  const id = sockets.length;
  sockets.push(socket);
  socket.on("close", () => {
    socketCloses++;
    if (sockets[id] !== socket) console.log("wrong socket", id);
    if (socketCloses === total) {
      console.log("sockets closed", socketCloses, (server as any)._connections);
    }
  });
  churn(id);
  if (sockets.length === total) setImmediate(destroyAll);
});

function destroyAll() {
  console.log("accepted", sockets.length, (server as any)._connections);
  let wrong = 0;
  // 77 and 200 share no factor, so this visits every socket out of order.
  for (let i = 0; i < total; i++) {
    sockets[(i * 77) % total].destroy();
    churn(i);
    if ((server as any)._connections !== total - 1 - i) wrong++;
  }
  console.log("destroyed", (server as any)._connections, "wrong counts", wrong);
  server.getConnections((error, count) => console.log("getConnections", error, count));
  server.close(() => console.log("close callback", (server as any)._connections));
  console.log("returned", server.listening, socketCloses);
  process.nextTick(() => console.log("tick"));
  Promise.resolve().then(() => console.log("promise"));
}

server.on("close", () => console.log("close", socketCloses));
server.listen(0, "127.0.0.1", () => {
  const port = (server.address() as any).port;
  // One at a time: macOS refuses connections past a backlog of 128.
  const connect = (left: number) => {
    if (left > 0) net.connect(port, "127.0.0.1", () => connect(left - 1));
  };
  connect(total);
});
