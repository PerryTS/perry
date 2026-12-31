// A failed connect to a pipe names its path, and has no port.
import net from "node:net";

const at = process.platform === "win32" ? "\\\\.\\pipe\\perry-no-such-pipe" : "/no/such/socket";
const show = (e: any) => [e.message, Object.entries(e)];
const run = (connect: () => net.Socket) =>
  new Promise<void>((resolve) => {
    const socket = connect();
    socket.on("connectionAttemptFailed", (address, port, family, e) =>
      console.log("attempt", address, port, family, show(e)),
    );
    socket.on("error", (e) => console.log("error", show(e)));
    socket.on("close", () => resolve());
  });
await run(() => net.connect(at));
await run(() => net.connect({ path: at }));
