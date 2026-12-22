import * as net from "node:net";

// Unreffing the socket inside a later `connectionAttempt` listener applies to
// the fresh handle of that attempt, so the connected socket does not keep the
// event loop alive. An unref on an earlier attempt does not carry over.
const server = net.createServer(peer => {
  peer.unref();
});
server.listen(0, "127.0.0.1", () => {
  const port = (server.address() as net.AddressInfo).port;
  let attempts = 0;
  const socket = net.connect({
    port,
    host: "custom.test",
    autoSelectFamily: true,
    // The default, 500 ms, ties with the guard below on a host that is slow to
    // refuse ::1.
    autoSelectFamilyAttemptTimeout: 100,
    lookup: (_h: string, _o: any, cb: any) =>
      setTimeout(
        () =>
          cb(null, [
            { address: "::1", family: 6 },
            { address: "127.0.0.1", family: 4 },
          ]),
        1,
      ),
  } as any);
  socket.on("connectionAttempt", (address: string) => {
    attempts++;
    console.log("attempt", attempts, address);
    if (attempts === 2) {
      socket.unref();
    }
  });
  socket.on("connect", () => {
    console.log("connected", socket.remoteAddress);
    server.unref();
  });
  // Fail loudly if the unreffed socket keeps the event loop alive.
  const guard = setTimeout(() => {
    console.log("still alive");
    process.exit(1);
  }, 500);
  guard.unref();
});
