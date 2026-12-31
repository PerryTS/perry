// Under SCHED_RR the primary accepts and gives the connections to its workers in turn.
import cluster from "node:cluster";
import http from "node:http";
import net from "node:net";

const WORKERS = 3;

function ask(port: number): Promise<string> {
  return new Promise((resolve) => {
    let received = "";
    const socket = net.connect(port, "127.0.0.1", () => {
      socket.write("GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    });
    socket.setEncoding("utf8");
    socket.on("data", (chunk) => (received += chunk));
    socket.on("error", (error: any) => resolve(error.code));
    socket.on("close", () => resolve(received.split("\r\n\r\n").pop()!));
  });
}

if (cluster.isPrimary) {
  cluster.schedulingPolicy = cluster.SCHED_RR;
  for (const kind of ["net", "http"]) {
    const ports = new Set<number>();
    const workers = [];
    for (let i = 0; i < WORKERS; i++) {
      const worker = cluster.fork({ KIND: kind, NAME: String(i) });
      const [address] = await new Promise<any[]>((resolve) =>
        worker.once("listening", (address) => resolve([address])));
      ports.add(address.port);
      workers.push(worker);
    }
    const [port] = ports;
    const served: Record<string, number> = {};
    for (let i = 0; i < WORKERS * 2; i++) {
      const answer = await ask(port);
      served[answer] = (served[answer] ?? 0) + 1;
    }
    console.log(kind, "ports:", ports.size, "served:", Object.entries(served).sort().join(" "));

    // One worker less: the others take its connections.
    const gone = new Promise((resolve) => workers[0].once("exit", resolve));
    workers[0].kill();
    await gone;
    const left = new Set([await ask(port), await ask(port)]);
    console.log(kind, "after an exit:", [...left].sort().join(" "));

    const exits = workers.slice(1).map((worker) => new Promise((resolve) => worker.once("exit", resolve)));
    cluster.disconnect();
    await Promise.all(exits);
    console.log(kind, "after disconnect:", await ask(port));
  }
} else {
  const name = "worker" + process.env.NAME;
  const server = process.env.KIND === "net"
    ? net.createServer((socket) => {
      socket.on("error", () => {});
      socket.once("data", () => socket.end(name));
    })
    : http.createServer((_req, res) => res.end(name));
  server.listen(0, "127.0.0.1");
}
