// agent-base and https-proxy-agent: `createSocket` awaits `connect()`, whose
// socket is a tunnel of a CONNECT proxy, with TLS over it for https.
import { readFileSync } from "node:fs";
import * as http from "node:http";
import * as https from "node:https";
import * as net from "node:net";
import { Agent } from "agent-base";
import { HttpsProxyAgent } from "https-proxy-agent";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);

const answer = (req: any, res: any) => {
  let body = "";
  req.on("data", (chunk: any) => (body += chunk));
  req.on("end", () => res.end(`${req.method} ${req.url} ${body}`));
};
const plain = http.createServer(answer);
const secure = https.createServer({ key, cert }, answer);
let tunnels = 0;
// The proxy's CONNECT, written with net: one tunnel per socket.
const proxy = net.createServer((client) => {
  client.on("error", () => {});
  client.once("data", (head) => {
    tunnels++;
    const [, port] = head.toString("latin1").split(" ")[1].split(":");
    const upstream = net.connect(Number(port), "127.0.0.1", () => {
      client.write("HTTP/1.1 200 Connection established\r\n\r\n");
      client.pipe(upstream).pipe(client);
    });
    upstream.on("error", () => client.destroy());
  });
});
const listen = (server: any) =>
  new Promise<number>((resolve) =>
    server.listen(0, "127.0.0.1", () => resolve(server.address().port)),
  );
const plainPort = await listen(plain);
const securePort = await listen(secure);
const proxyPort = await listen(proxy);
const through = `http://127.0.0.1:${proxyPort}`;

function ask(label: string, target: string, options: any, body?: string) {
  return new Promise<void>((resolve) => {
    const before = tunnels;
    const done = (text: string) => {
      clearTimeout(timer);
      console.log(`${label}: ${text}; tunnels ${tunnels - before}`);
      resolve();
    };
    const timer = setTimeout(() => done("no answer"), 3000);
    const module: any = target.startsWith("https:") ? https : http;
    try {
      const req = module.request(target, { ca: cert, ...options }, (res: any) => {
        let text = "";
        res.on("data", (chunk: any) => (text += chunk));
        res.on("end", () => done(`${res.statusCode} ${text}`));
      });
      req.on("error", (error: any) => done(`error ${error.code ?? error.message}`));
      req.end(body);
    } catch (error: any) {
      done(`threw ${error.code ?? error.message}`);
    }
  });
}
const http1 = (path: string) => `http://127.0.0.1:${plainPort}${path}`;
const https1 = (path: string) => `https://localhost:${securePort}${path}`;

class Direct extends Agent {
  async connect(_req: any, options: any): Promise<any> {
    console.log("connect", options.secureEndpoint, typeof options.port);
    return net.connect(options.port, "127.0.0.1");
  }
}
class Denied extends Agent {
  async connect(): Promise<any> {
    throw Object.assign(new Error("address refused"), { code: "E_REFUSED" });
  }
}
class Delegating extends Agent {
  async connect(_req: any, options: any): Promise<any> {
    return options.secureEndpoint ? new https.Agent() : new http.Agent();
  }
}

for (const options of [{}, { keepAlive: true }, { maxSockets: 1 }]) {
  const name = JSON.stringify(options);
  console.log(name);
  const direct = new Direct(options);
  await ask("agent-base", http1("/direct"), { agent: direct });
  const tunnel = new HttpsProxyAgent(through, options);
  await ask("https-proxy https", https1("/get"), { agent: tunnel });
  await ask("https-proxy post", https1("/post"), { agent: tunnel, method: "POST" }, "body");
  const tunnelPlain = new HttpsProxyAgent(through, options);
  await ask("https-proxy http", http1("/tunnel"), { agent: tunnelPlain });
  // agent-base holds each place with a socket of its own while it connects.
  const several = new HttpsProxyAgent(through, options);
  let most = 0;
  const { connect } = several;
  several.connect = async function (...args: any[]) {
    const held = Object.values<any[]>((several as any).sockets).flat().length;
    most = Math.max(most, held);
    return (connect as any).apply(this, args);
  } as any;
  await Promise.all(["/a", "/b", "/c"].map((path) => new Promise<void>((resolve) => {
    https.get(https1(path), { ca: cert, agent: several }, (res) => res.resume().on("end", resolve));
  })));
  console.log("three at once answered, places held", most);
  for (const agent of [direct, tunnel, tunnelPlain, several]) agent.destroy();
}
await ask("connect() throws", http1("/x"), { agent: new Denied() });
await ask("connect() throws, https", https1("/x"), { agent: new Denied() });
await ask("connect() gives an Agent", http1("/x"), { agent: new Delegating() });
await ask("connect() gives an Agent, https", https1("/x"), { agent: new Delegating() });
await ask("untrusted", https1("/x"), { agent: new HttpsProxyAgent(through), ca: undefined });
// The servers may still hold the connection whose handshake the client gave up.
process.exit();
