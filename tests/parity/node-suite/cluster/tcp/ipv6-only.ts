// A worker's `ipv6Only` reaches the listener that the primary owns.
import cluster from "node:cluster";
import http from "node:http";
import net from "node:net";

function connects(address: string, port: number): Promise<string> {
  return new Promise((resolve) => {
    const socket = net.connect(port, address, () => {
      socket.destroy();
      resolve("connected");
    });
    socket.on("error", (error: any) => resolve(error.code));
  });
}

if (cluster.isPrimary) {
  for (const policy of [cluster.SCHED_RR, cluster.SCHED_NONE]) {
    cluster.schedulingPolicy = policy;
    for (const kind of ["net", "http"]) {
      for (const only of ["1", ""]) {
        const worker = cluster.fork({ KIND: kind, ONLY: only });
        const [port] = await new Promise<number[]>((resolve) =>
          worker.on("message", (message: any) => resolve([message.port])));
        const answers = [await connects("::1", port), await connects("127.0.0.1", port)];
        console.log(kind, "ipv6Only", only === "1", answers.join(" "));
        const gone = new Promise((resolve) => worker.on("exit", resolve));
        worker.kill();
        await gone;
      }
    }
  }
} else {
  const server: any = process.env.KIND === "net"
    ? net.createServer((socket) => socket.on("error", () => {}))
    : http.createServer();
  server.listen({ port: 0, host: "::", ipv6Only: process.env.ONLY === "1" }, () => {
    process.send!({ port: server.address().port });
  });
}
