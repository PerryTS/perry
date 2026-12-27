// The error of a TLS socket stays in `errored` after the socket closed, on
// either side, for an error of `destroy()` and for one of the network.
import { readFileSync } from "node:fs";
import net from "node:net";
import tls from "node:tls";

const key = readFileSync(new URL("../fixtures/localhost-key.pem", import.meta.url));
const cert = readFileSync(new URL("../fixtures/localhost-cert.pem", import.meta.url));
const boom = new Error("boom");

/** Says at each step whether `errored` is the error that the program heard. */
function watch(name: string, socket: any): Promise<void> {
  return new Promise((done) => {
    let heard: any = "none";
    const see = (step: string) => {
      if (heard === "none") console.log(name, step, "no error", socket.errored);
      else console.log(name, step, socket.destroyed, socket.errored === heard, heard === boom);
    };
    socket.on("error", (error: any) => {
      heard = error;
      see("error");
    });
    socket.on("close", () => {
      see("close");
      setImmediate(() => see("tick"));
      setTimeout(() => {
        see("later");
        console.log(name, "keys", Object.getOwnPropertyNames(socket).filter((key) => key.includes("error")));
        done();
      }, 100);
    });
  });
}
const listen = (server: any) =>
  new Promise<number>((resolve) => server.listen(0, "127.0.0.1", () => resolve(server.address().port)));

async function run(name: string, onServer: (socket: any) => void, onClient: (socket: any) => void) {
  const sides: Promise<void>[] = [];
  const server = tls.createServer({ key, cert }, (socket: any) => {
    if (name.includes("server")) sides.push(watch(name, socket));
    else socket.on("error", () => {});
    socket.resume();
    onServer(socket);
  });
  const port = await listen(server);
  // Between the two, so that a reset reaches the raw connection of either.
  const relay = net.createServer((near: any) => {
    const far: any = net.connect(port, "127.0.0.1");
    near.on("error", () => {});
    far.on("error", () => {});
    near.on("close", () => far.destroy());
    far.on("close", () => near.destroy());
    near.pipe(far);
    far.pipe(near);
    if (name.startsWith("network")) {
      setTimeout(() => (name.includes("server") ? far : near).resetAndDestroy(), 150);
    }
  });
  const client: any = tls.connect({ port: await listen(relay), host: "127.0.0.1", rejectUnauthorized: false });
  if (name.includes("client")) sides.push(watch(name, client));
  else client.on("error", () => {});
  client.resume();
  await new Promise<void>((connected) =>
    client.on("secureConnect", () => {
      onClient(client);
      connected();
    }),
  );
  await new Promise((later) => setTimeout(later, 50));
  await Promise.all(sides);
  client.destroy();
  relay.close();
  await new Promise((closed) => server.close(closed));
}

const nothing = () => {};
await run("destroy server", (socket) => socket.destroy(boom), nothing);
await run("destroy client", nothing, (socket) => socket.destroy(boom));
await run("network server", nothing, nothing);
await run("network client", nothing, nothing);
await run("plain server", (socket) => socket.destroy(), nothing);
