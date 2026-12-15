import * as dgram from "node:dgram";

const big = Buffer.alloc(70000); // over the datagram limit: the send syscall fails with EMSGSIZE
const quiet = dgram.createSocket("udp4");
quiet.send(big, 9, "127.0.0.1");
const loud = dgram.createSocket("udp4");
let events = 0;
loud.on("error", () => events++);
loud.send(big, 9, "127.0.0.1");
const code = await new Promise<string>((resolve) =>
  loud.send(big, 9, "127.0.0.1", (error) => resolve(error?.code ?? "none")),
);
console.log("callback:", code, "error events:", events);
quiet.close();
loud.close();
