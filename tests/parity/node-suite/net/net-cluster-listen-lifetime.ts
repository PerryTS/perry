import cluster from "node:cluster";
import * as net from "node:net";

if (process.env.PERRY_TEST_SCHED === "none") {
    cluster.schedulingPolicy = cluster.SCHED_NONE;
}

if (cluster.isPrimary) {
    // The first worker keeps all three index groups alive in the primary.
    const anchor = cluster.fork();
    anchor.once("message", (anchorPorts: string) => {
        const second = cluster.fork();
        second.once("message", (otherPorts: string) => {
            const a = anchorPorts.split(",");
            const b = otherPorts.split(",");
            console.log("three distinct", a[0] !== a[1] && a[0] !== a[2] && a[1] !== a[2]);
            console.log("high water", b[0] === a[0] && b[1] === a[1] && b[2] === a[2]);
            console.log("reset after last close", b[3] === a[0]);
            anchor.send("done");
            second.send("done");
        });
    });
} else {
    const first = net.createServer();
    const second = net.createServer();
    const third = net.createServer();
    const port = (s: any) => String(s.address().port);
    first.listen(0, "127.0.0.1", () => second.listen(0, "127.0.0.1", () => {
        const prefix = port(first) + "," + port(second) + ",";
        // The module slot is the owner of the index Map across collection.
        (globalThis as any).gc?.();
        if (cluster.worker!.id === 1) {
            third.listen(0, "127.0.0.1", () => process.send!(prefix + port(third)));
        } else {
            second.close(() => third.listen(0, "127.0.0.1", () => {
                const ports = prefix + port(third);
                third.close(() => first.close(() => first.listen(0, "127.0.0.1", () => {
                    process.send!(ports + "," + port(first));
                })));
            }));
        }
    }));
    process.once("message", () => {
        if (cluster.worker!.id === 1) {
            third.close(() => second.close(() => first.close(() => process.disconnect!())));
        } else {
            first.close(() => process.disconnect!());
        }
    });
}
