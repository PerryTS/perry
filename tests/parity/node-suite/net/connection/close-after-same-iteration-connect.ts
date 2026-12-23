// A socket destroyed while its custom `lookup` is pending emits 'close' from
// the close-callbacks phase. A literal-address connect started in the same
// timer callback issues connect(2) on the next tick, so once the loopback
// handshake is done (the busy wait in a later tick gives it time) it completes
// in that iteration's poll phase, and its connect callback runs before the
// 'close' (#16222).
import * as net from "node:net";

const server = net.createServer((socket) => {
  socket.on("data", () => socket.end("pong"));
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;

const slowLookup = (_host: string, options: any, callback: any) => {
  setTimeout(() => {
    if (options && options.all) callback(null, [{ address: "127.0.0.1", family: 4 }]);
    else callback(null, "127.0.0.1", 4);
  }, 300);
};

const first = net.connect({ port, host: "slow.test", lookup: slowLookup } as any);
first.on("error", (error: any) => console.log("first error", error.code));
first.on("close", () => console.log("first closed"));
setTimeout(() => {
  first.destroy();
  const second = net.connect(port, "127.0.0.1", () => {
    console.log("literal connected");
    second.write("ping");
  });
  second.on("data", (data) => console.log("got", String(data)));
  second.on("close", () => {
    console.log("literal closed");
    server.close();
  });
  process.nextTick(() => {
    const until = Date.now() + 20;
    while (Date.now() < until) {}
  });
}, 20);
