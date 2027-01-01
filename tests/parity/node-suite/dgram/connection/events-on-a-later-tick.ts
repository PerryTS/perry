// 'listening', 'connect' and 'close' come after the call that causes them, so a
// listener attached on the next line sees them.
import * as dgram from "node:dgram";

const log: string[] = [];
const attempt = (name: string, run: () => unknown) => {
  try {
    run();
    log.push(name);
  } catch (error: any) {
    log.push(`${name}: ${error.code}`);
  }
};

const peer = dgram.createSocket("udp4");
peer.bind(0, "127.0.0.1", () => log.push("listening callback"));
log.push("after bind");
peer.on("listening", () => {
  log.push("listening event");
  setImmediate(connect);
});

function connect() {
  const client = dgram.createSocket("udp4");
  client.on("connect", () => log.push("connect event"));
  client.connect(peer.address().port, "127.0.0.1", () => log.push("connect callback"));
  log.push("after connect");
  attempt("remoteAddress", () => client.remoteAddress());
  attempt("disconnect", () => client.disconnect());
  attempt("second connect", () => client.connect(1, "127.0.0.1"));
  process.nextTick(() => log.push("tick"));
  Promise.resolve().then(() => log.push("microtask"));
  setImmediate(() => {
    attempt("connected", () => client.remoteAddress());
    client.close(() => log.push("close callback"));
    client.on("close", () => log.push("close event"));
    log.push("after close");
    const early = dgram.createSocket("udp4");
    early.on("connect", () => log.push("connect of a closed socket"));
    early.connect(peer.address().port, "127.0.0.1");
    early.close();
    setImmediate(() => peer.close(() => console.log(log.join("\n"))));
  });
}
