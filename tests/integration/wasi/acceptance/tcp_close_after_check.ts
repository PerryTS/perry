import * as net from "node:net";

// A destroyed socket's 'close' comes from its handle's close callback, which
// runs in the close-callbacks phase after the check phase: an immediate queued
// beside the destroy runs first. Handles closed in one turn close newest first.
const server = net.createServer(peer => {
  peer.on("error", () => {});
});
server.listen(0, "127.0.0.1", () => {
  const port = (server.address() as net.AddressInfo).port;
  let connected = 0;
  const onConnect = () => {
    if (++connected < 2) return;
    setTimeout(() => {
      first.destroy();
      second.destroy();
      setImmediate(() => console.log("immediate"));
    }, 1);
  };
  const first = net.connect(port, "127.0.0.1", onConnect);
  const second = net.connect(port, "127.0.0.1", onConnect);
  let closed = 0;
  const onClose = (name: string) => () => {
    console.log("close", name);
    if (++closed === 2) server.close();
  };
  first.on("close", onClose("first"));
  second.on("close", onClose("second"));
});
