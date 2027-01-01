// The server of a cluster worker asks its own list.
import cluster from "node:cluster";
import net from "node:net";
import { once } from "node:events";

if (cluster.isPrimary) {
  for (const mode of ["blocked", "open"]) {
    const worker = cluster.fork({ BLOCK_LIST_MODE: mode });
    const [port] = (await once(worker, "message")) as [number];
    const client = net.connect(port, "127.0.0.1");
    let text = "";
    client.on("data", (chunk) => (text += chunk));
    client.on("error", () => {});
    await once(client, "close");
    console.log(mode, JSON.stringify(text));
    worker.send("close");
    await once(worker, "exit");
  }
} else {
  const blockList = new net.BlockList();
  if (process.env.BLOCK_LIST_MODE === "blocked") blockList.addAddress("127.0.0.1");
  const server = net.createServer({ blockList } as any, (socket) => {
    socket.on("error", () => {});
    socket.end("hello");
  });
  server.listen(0, "127.0.0.1", () => process.send!((server.address() as any).port));
  process.on("message", () => server.close(() => process.disconnect!()));
}
