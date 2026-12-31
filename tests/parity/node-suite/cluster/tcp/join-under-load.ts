// Under SCHED_RR no connection is lost while more workers join the listen.
import cluster from "node:cluster";
import net from "node:net";

const WORKERS = 6;

function ask(port: number): Promise<string> {
  return new Promise((resolve) => {
    let received = "";
    const socket = net.connect(port, "127.0.0.1", () => socket.write("?"));
    socket.setEncoding("utf8");
    socket.on("data", (chunk) => (received += chunk));
    socket.on("error", (error: any) => resolve(error.code));
    socket.on("close", () => resolve(received || "closed"));
  });
}

if (cluster.isPrimary) {
  cluster.schedulingPolicy = cluster.SCHED_RR;
  const joined = () => new Promise<number>((resolve) => {
    cluster.fork().once("listening", ({ port }) => resolve(port));
  });
  const port = await joined();
  let isJoining = true;
  const answers = new Set<string>();
  const clients = Array.from({ length: 8 }, async () => {
    while (isJoining) answers.add(await ask(port));
  });
  await Promise.all(Array.from({ length: WORKERS - 1 }, joined));
  isJoining = false;
  await Promise.all(clients);
  console.log([...answers].join());
  cluster.disconnect();
} else {
  net.createServer((socket) => {
    socket.on("error", () => {});
    socket.once("data", () => socket.end("ok"));
  }).listen(0, "127.0.0.1");
}
