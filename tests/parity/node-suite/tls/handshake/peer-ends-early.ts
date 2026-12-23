import * as https from "node:https";
import * as net from "node:net";
import * as tls from "node:tls";

// A client whose peer ends the connection before it is secure.

const peers: Record<string, (socket: net.Socket) => void> = {
  "ends at once": (socket) => socket.end(),
  "ends after the ClientHello": (socket) => socket.once("data", () => socket.end()),
  "ends inside a record": (socket) =>
    socket.once("data", () => socket.end(Buffer.from([22, 3, 3, 0, 100, 2, 0]))),
};

for (const [title, peer] of Object.entries(peers)) {
  const server = net.createServer((socket) => {
    socket.on("error", () => {});
    peer(socket);
    socket.resume();
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const { port } = server.address() as net.AddressInfo;
  const describe = (error: any) =>
    [error.code, error.message, error.host, error.port === port, "path" in error, "localAddress" in error].join(", ");
  const host = "127.0.0.1";
  const clients: Record<string, () => tls.TLSSocket> = {
    options: () => tls.connect({ host, port }),
    "TLS 1.2": () => tls.connect({ host, port, maxVersion: "TLSv1.2" }),
    positional: () => tls.connect(port, host),
    "over a socket": () => tls.connect({ socket: net.connect(port, host) }),
    "ended first": () => tls.connect({ host, port }).end("bye"),
  };
  for (const [name, connect] of Object.entries(clients)) {
    const events: string[] = [];
    await new Promise<void>((done) => {
      const client = connect();
      const limit = setTimeout(() => {
        events.push("never closed");
        client.destroy();
        done();
      }, 5000);
      client.on("secureConnect", () => events.push("secureConnect"));
      client.on("end", () => events.push(`end, destroyed ${client.destroyed}`));
      client.on("error", (error) => events.push(describe(error)));
      client.on("close", (hadError) => {
        clearTimeout(limit);
        events.push(`close ${hadError}`);
        done();
      });
    });
    console.log(`${title}, ${name}: ${events.join(" | ")}`);
  }
  const failure = await new Promise<any>((done) =>
    https.get({ host, port, agent: false }).on("error", done));
  console.log(`${title}, https: ${failure.code} ${failure.message}`);
  await new Promise<void>((done) => server.close(() => done()));
}
