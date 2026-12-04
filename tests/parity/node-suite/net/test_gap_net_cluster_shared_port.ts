import cluster from "node:cluster";
import * as net from "node:net";

if (cluster.isPrimary) {
    const ports: number[] = [];
    for (let i = 0; i < 2; ++i) {
        const worker = cluster.fork();
        worker.on("message", (port: number) => {
            ports.push(port);
            if (ports.length === 2) {
                console.log("same port", ports[0] === ports[1]);
                for (const id in cluster.workers) cluster.workers[id]!.send("close");
            }
        });
    }
} else {
    const server = net.createServer();
    server.listen(0, "127.0.0.1", () => {
        process.send!((server.address() as any).port);
    });
    process.on("message", () => server.close(() => process.disconnect!()));
}
