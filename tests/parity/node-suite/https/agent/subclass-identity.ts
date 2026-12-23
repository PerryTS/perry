// An Agent subclass with overridden hooks shares a socket only between requests
// that trust its peer the same way, and a tunnel's sockets both close.
import { readFileSync } from "node:fs";
import * as https from "node:https";
import * as net from "node:net";
import * as tls from "node:tls";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);
let served = 0;
const server = https.createServer({ key, cert }, (_req, res) => {
  served++;
  res.end("ok");
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;

function ask(label: string, agent: https.Agent, options: any = {}) {
  return new Promise<void>((resolve) => {
    const req = https.get({ host: "127.0.0.1", port, agent, ...options }, (res) => {
      res.resume();
      res.on("end", () => {
        console.log(`${label}: reused ${req.reusedSocket}, served ${served}`);
        setImmediate(resolve);
      });
    });
    req.on("error", (error: any) => {
      console.log(`${label}: ${error.code}, served ${served}`);
      setImmediate(resolve);
    });
  });
}

class Hooked extends https.Agent {
  reuseSocket(socket: any, req: any): any {
    // @ts-ignore
    super.reuseSocket(socket, req);
  }
}
class OneName extends https.Agent {
  getName(): string {
    return "all";
  }
}
for (const Kind of [Hooked, OneName]) {
  console.log(Kind.name);
  const agent = new Kind({ keepAlive: true, ca: cert });
  const wrong = { servername: "wrong.test" };
  await ask("own check", agent, {
    ...wrong,
    checkServerIdentity: (host: string) => void console.log("asked", host),
  });
  await ask("default check", agent, wrong);
  await ask("right name", agent, { servername: "localhost" });
  await ask("right name again", agent, { servername: "localhost" });
  agent.destroy();
}
{
  const agent = new Hooked({ keepAlive: true });
  await ask("accepts any", agent, { rejectUnauthorized: false });
  await ask("rejects", agent);
  agent.destroy();
}
{
  const closes: Promise<unknown>[] = [];
  class Tunnel extends https.Agent {
    createConnection(options: any): any {
      const inner = net.connect(port, "127.0.0.1");
      const outer = tls.connect({ ...options, socket: inner });
      closes.push(new Promise((done) => inner.on("close", () => done("inner"))));
      closes.push(new Promise((done) => outer.on("close", () => done("outer"))));
      return outer;
    }
  }
  await ask("tunnel", new Tunnel({ rejectUnauthorized: false }));
  console.log("closed:", await Promise.all(closes));
  const req = https.request({
    host: "127.0.0.1",
    port,
    agent: new Tunnel({ rejectUnauthorized: false }),
  });
  req.on("error", (error: any) => console.log(error.code));
  req.on("socket", (socket) => {
    socket.on("secureConnect", () => req.destroy());
  });
  req.flushHeaders();
  console.log("closed:", await Promise.all(closes));
}

server.closeAllConnections();
server.close();
