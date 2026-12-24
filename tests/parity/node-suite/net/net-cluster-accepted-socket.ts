import cluster from "node:cluster";
import * as net from "node:net";

if (process.env.PERRY_TEST_SCHED === "none") {
    cluster.schedulingPolicy = cluster.SCHED_NONE;
}

if (cluster.isPrimary) {
    const worker = cluster.fork();
    worker.once("message", (port: number) => {
        let reply = "";
        const client = net.connect(port, "127.0.0.1", () => client.write("ping"));
        client.on("data", (chunk: Buffer) => { reply += chunk.toString(); });
        client.once("end", () => {
            console.log("adopted socket", reply);
            worker.send("close");
        });
        worker.once("exit", () => {
            const local = net.createServer();
            local.listen(port, "127.0.0.1", () => {
                console.log("released port", (local.address() as any).port === port);
                local.close();
            });
        });
    });
} else {
    const server = net.createServer((socket) => {
        socket.once("data", (chunk: Buffer) => {
            socket.end(chunk.toString() + " " + socket.remoteAddress);
        });
    });
    server.listen(0, "127.0.0.1", () => process.send!((server.address() as any).port));
    process.once("message", () => server.close(() => process.disconnect!()));
}
