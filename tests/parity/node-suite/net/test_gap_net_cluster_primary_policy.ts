import cluster from "node:cluster";
import * as net from "node:net";

const none = process.env.PERRY_TEST_SCHED === "none";
if (none) cluster.schedulingPolicy = cluster.SCHED_NONE;
if (cluster.isPrimary) {
    const one = cluster.fork();
    one.once("message", (ports: string) => {
        // Node freezes the listen policy on the first setup.
        cluster.schedulingPolicy = none ? cluster.SCHED_RR : cluster.SCHED_NONE;
        const two = cluster.fork();
        two.once("message", () => {
            const p = ports.split(",");
            let routed = 0;
            let firstWorker = 0;
            const request = (n: number) => {
                if (n === 8) {
                    console.log("routed", routed);
                    if (!none) console.log("first worker accepts", firstWorker);
                    one.send("close");
                    two.send("close");
                    return;
                }
                const group = n % 2;
                let data = "";
                const client = net.connect(Number(p[group]), "127.0.0.1");
                client.on("data", (chunk: Buffer) => { data += chunk.toString(); });
                client.once("end", () => {
                    const reply = data.split(",");
                    if (reply[0] === String(group)) routed++;
                    if (reply[1] === "1") firstWorker++;
                    request(n + 1);
                });
            };
            request(0);
        });
    });
} else {
    // A worker can mutate its environment before listening.
    if (cluster.worker!.id === 2) process.env.NODE_CLUSTER_SCHED_POLICY = none ? "rr" : "none";
    const a = net.createServer(socket => socket.end("0," + cluster.worker!.id));
    const b = net.createServer(socket => socket.end("1," + cluster.worker!.id));
    a.listen(0, "127.0.0.1", () => b.listen(0, "127.0.0.1", () => {
        process.send!(String((a.address() as any).port) + "," + String((b.address() as any).port));
    }));
    process.once("message", () => b.close(() => a.close(() => process.disconnect!())));
}
