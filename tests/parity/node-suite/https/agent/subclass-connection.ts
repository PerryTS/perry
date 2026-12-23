// https requests through an Agent subclass: the override connects, the TLS
// options of the request and of the Agent reach it, and a proxy-style Agent
// gets a tunnel first and puts TLS on that socket.
import { readFileSync } from "node:fs";
import * as https from "node:https";
import * as net from "node:net";
import * as tls from "node:tls";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);

let connections = 0;
const server = https.createServer(
  { key, cert },
  (req, res) => res.end(`secure ${req.url}`),
);
server.on("connection", () => connections++);
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;

let tunnels = 0;
const proxy = net.createServer((client) => {
  client.on("error", () => {});
  client.once("data", (chunk) => {
    const target = chunk.toString("latin1").split(" ")[1];
    if (target === "blocked.test:443") {
      client.end("HTTP/1.1 403 Forbidden\r\n\r\n");
      return;
    }
    tunnels++;
    const upstream = net.connect(port, "127.0.0.1", () => {
      client.write("HTTP/1.1 200 Connection established\r\n\r\n");
      upstream.pipe(client);
      client.pipe(upstream);
    });
    upstream.on("error", () => client.destroy());
    client.on("close", () => upstream.destroy());
  });
});
await new Promise<void>((resolve) => proxy.listen(0, "127.0.0.1", resolve));
const proxyPort = (proxy.address() as net.AddressInfo).port;

function ask(label: string, agent: any, options: any = {}) {
  return new Promise<void>((resolve) => {
    const before = [connections, tunnels];
    const done = (outcome: string) => {
      console.log(
        `${label}: ${outcome}, server ${connections - before[0]}, tunnels ${
          tunnels - before[1]
        }`,
      );
      setImmediate(resolve);
    };
    try {
      https.get(
        { host: "127.0.0.1", port, path: "/s", agent, ...options },
        (res) => {
          let text = "";
          res.on("data", (chunk) => (text += chunk));
          res.on("end", () => done(text));
        },
      ).on("error", (error: any) => done(`error ${error.message}`));
    } catch (error: any) {
      done(`threw ${error.message}`);
    }
  });
}

class Direct extends https.Agent {
  opened = 0;
  createConnection(options: any, callback?: any): any {
    this.opened++;
    console.log("options:", options.rejectUnauthorized, !!options.ca);
    // @ts-ignore
    return super.createConnection(options, callback);
  }
}
await ask("agent options", new Direct({ rejectUnauthorized: false }));
await ask("request options", new Direct(), { rejectUnauthorized: false });
await ask("agent ca", new Direct({ ca: cert }), { servername: "localhost" });
{
  const agent = new Direct({ rejectUnauthorized: false, keepAlive: true });
  await ask("first", agent);
  await ask("second", agent);
  console.log("opened:", agent.opened);
  agent.destroy();
}

class Filter extends https.Agent {
  refuse: (callback: any) => any;
  constructor(refuse: (callback: any) => any) {
    super({ rejectUnauthorized: false });
    this.refuse = refuse;
  }
  createConnection(_options: any, callback?: any): any {
    return this.refuse(callback);
  }
}
await ask("thrown", new Filter(() => {
  throw new Error("blocked");
}));
await ask("callback error", new Filter((callback) => {
  callback(new Error("refused"));
}));
await ask("callback", new Filter((callback) => {
  const socket = tls.connect(
    { host: "127.0.0.1", port, rejectUnauthorized: false },
    () => callback(null, socket),
  );
}));

// The tunnel of a proxy Agent, written by hand on the socket.
class ProxyAgent extends https.Agent {
  createConnection(options: any, callback?: any): any {
    const socket = net.connect(proxyPort, "127.0.0.1", () => {
      const target = `${options.host}:${options.port}`;
      socket.write(`CONNECT ${target} HTTP/1.1\r\nHost: ${target}\r\n\r\n`);
      let head = "";
      socket.on("data", function onData(chunk) {
        head += chunk.toString("latin1");
        if (!head.includes("\r\n\r\n")) return;
        socket.removeListener("data", onData);
        const status = Number(head.split(" ")[1]);
        if (status !== 200) {
          socket.destroy();
          callback(new Error(`proxy said ${status}`));
          return;
        }
        callback(null, tls.connect({ ...options, socket }));
      });
    });
    socket.on("error", callback);
  }
}
const agent = new ProxyAgent({ rejectUnauthorized: false });
await ask("proxy", agent);
await ask("proxy blocked", agent, { host: "blocked.test", port: 443 });
const kept = new ProxyAgent({ rejectUnauthorized: false, keepAlive: true });
await ask("proxy keep-alive", kept);
await ask("proxy reused", kept);
kept.destroy();

proxy.close();
server.closeAllConnections();
server.close();
