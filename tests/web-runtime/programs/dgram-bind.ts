import * as dgram from "node:dgram";
import { once } from "node:events";

const bound = dgram.createSocket("udp4");
bound.on("listening", () => console.log("listening"));
bound.on("error", (e: any) => console.log("bind error", e.code, e.syscall));
bound.bind(0);
console.log("bind returned");

const sender = dgram.createSocket("udp4");
sender.send("x", 9, "127.0.0.1", (e: any) => console.log("send callback", e.code, e.syscall));

const awaited = dgram.createSocket("udp4");
awaited.bind(0);
try {
    await once(awaited, "listening");
} catch (e: any) {
    console.log("once rejected", e.code, e.syscall);
}

// A bind that failed on a socket closed in the same tick is dropped, as in Node.
const closed = dgram.createSocket("udp4");
closed.bind(0);
closed.close();
