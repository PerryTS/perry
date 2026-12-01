import * as net from "node:net";

// A custom lookup's addresses are tried in order. The server listens on IPv4
// only, so an IPv6 loopback answer is refused and the next address connects.
const server = net.createServer(socket => socket.pipe(socket));
server.listen(0, "127.0.0.1", async () => {
  const port = (server.address() as net.AddressInfo).port;
  const attempt = (label: string, options: any) => new Promise<void>(resolve => {
    const socket = net.connect({ port, host: "custom.test", ...options });
    const note = (...args: any[]) => console.log(label, ...args);
    socket.on("lookup", (_err: any, address: any, family: any) => note("lookup", address, family));
    let pending = options.write;
    const write = () => { if (pending) socket.write(pending); pending = undefined; };
    socket.on("connectionAttempt", (address: string, _port: number, family: number) => {
      note("attempt", address, family);
      // Written before any attempt succeeds: held for the one that does.
      if (options.early) write();
    });
    socket.on("connectionAttemptFailed", (address: string, _port: number, family: number, err: any) =>
      note("failed", address, family === 4 ? err.code : family));
    socket.on("connect", () => { note("connect", socket.remoteAddress); write(); });
    socket.on("data", data => { note("data", String(data)); socket.end(); });
    socket.on("error", (err: any) => note("error", err.name, err.errors?.length));
    socket.on("close", hadError => { note("close", hadError); resolve(); });
  });

  await attempt("one", {
    family: 4, write: "one",
    lookup: (_h: string, _o: any, cb: any) => setTimeout(() => cb(null, "127.0.0.1", 4), 1),
  });
  await attempt("same", {
    write: "same",
    lookup: (_h: string, _o: any, cb: any) => setTimeout(() => cb(null, [
      { address: "127.0.0.1", family: 4 }, { address: "127.0.0.1", family: 4 },
    ]), 1),
  });
  await attempt("fallback", {
    write: "fallback", early: true,
    lookup: (_h: string, _o: any, cb: any) => setTimeout(() => cb(null, [
      { address: "::1", family: 6 }, { address: "127.0.0.1", family: 4 },
    ]), 1),
  });
  await new Promise<void>(resolve => server.close(() => resolve()));
  await attempt("refused", {
    lookup: (_h: string, _o: any, cb: any) => setTimeout(() => cb(null, [
      { address: "::1", family: 6 }, { address: "127.0.0.1", family: 4 },
    ]), 1),
  });
  // Destroyed between two attempts: the next one never starts.
  await new Promise<void>(resolve => {
    const socket = net.connect({
      port, host: "custom.test",
      lookup: (_h: string, _o: any, cb: any) => setTimeout(() => cb(null, [
        { address: "::1", family: 6 }, { address: "127.0.0.1", family: 4 },
      ]), 1),
    } as any);
    socket.on("connectionAttempt", (address: string) => console.log("between attempt", address));
    socket.on("connectionAttemptFailed", (address: string) => {
      console.log("between failed", address);
      socket.destroy();
    });
    socket.on("close", hadError => { console.log("between close", hadError); resolve(); });
  });
});
