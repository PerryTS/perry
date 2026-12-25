// Writes that are pending when the socket is destroyed fail in the context of
// the first of them, not in that of the socket or of the code that destroys it.
import * as net from "node:net";
import { AsyncLocalStorage } from "node:async_hooks";

const storage = new AsyncLocalStorage<string>();
const server = net.createServer((peer) => {
  peer.on("error", () => {});
  peer.pause();
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const { port } = server.address() as net.AddressInfo;
const socket = storage.run("socket", () => net.connect(port, "127.0.0.1"));
await new Promise<void>((resolve) => socket.on("connect", () => resolve()));
for (const name of ["first", "second"]) {
  storage.run(name, () =>
    socket.write(Buffer.alloc(8_000_000), (error) => {
      console.log(name, Boolean(error), storage.getStore());
    }),
  );
}
const closed = new Promise<void>((resolve) =>
  socket.on("close", () => {
    console.log("close", storage.getStore());
    resolve();
  }),
);
storage.run("destroyer", () => socket.destroy());
await closed;
process.exit(0);
