// `checkServerIdentity` runs once per handshake, after it, with the peer's
// certificate, only when the chain verified, and before the socket is
// `authorized` (onConnectSecure in lib/internal/tls/wrap.js). tls.connect,
// https.request and https.Agent.
import https from "node:https";
import tls from "node:tls";
import { readFileSync } from "node:fs";

const fixture = new URL("../fixtures/", import.meta.url);
const read = (name: string) => readFileSync(new URL(name, fixture), "utf8");
const key = read("localhost-key.pem");
const cert = read("cause-leaf.pem");
const ca = read("cause-ca.pem");

const coded = (code: string) => Object.assign(new Error(code), { code });
const isLeaf = (peer: any) => peer?.subject?.CN === "localhost" && peer.raw.length > 100;
const callbacks: [string, (host: string, peer: any) => any][] = [
  ["refuses the real leaf", (_host, peer) => (isLeaf(peer) ? coded("E_LEAF") : undefined)],
  ["accepts only the real leaf", (_host, peer) => (isLeaf(peer) ? undefined : coded("E_NOT_LEAF"))],
];
const state = (socket: any) => `${socket.authorized} ${socket.authorizationError}`;
const base = { host: "127.0.0.1", servername: "localhost" };

const tlsServer = tls.createServer({ key, cert }, (socket) => {
  socket.on("error", () => {});
  socket.end();
});
let served = 0;
const httpsServer = https.createServer({ key, cert }, (_request, response) => {
  served++;
  response.end("ok");
});
for (const server of [tlsServer, httpsServer]) server.on("tlsClientError", () => {});
const port = (server: any) => server.address().port;

function viaTls(options: any, check: any): Promise<string> {
  return new Promise((resolve) => {
    const log: string[] = [];
    const socket: any = tls.connect({
      ...base, ...options, port: port(tlsServer),
      checkServerIdentity: (host: string, peer: any) => {
        log.push(`asked ${host} ${peer.subject?.CN} by ${peer.issuer?.CN}, ${state(socket)}`);
        return check(host, peer);
      },
    } as any);
    socket.on("secureConnect", () => {
      log.push(`secure ${state(socket)}`);
      socket.destroy();
    });
    socket.on("error", (error: any) => log.push(`error ${error.code} ${socket.authorized}`));
    socket.on("close", () => resolve(log.join("; ")));
  });
}

function viaHttps(options: any, check: any): Promise<string> {
  return new Promise((resolve) => {
    const log: string[] = [];
    let request: any;
    const ask = (host: string, peer: any) => {
      log.push(`asked ${host} ${peer.subject?.CN} by ${peer.issuer?.CN}, ${state(request.socket)}`);
      return check(host, peer);
    };
    request = https.request(
      { agent: false, ...base, ...options, port: port(httpsServer), checkServerIdentity: ask } as any,
      (response: any) => {
        log.push(`response ${state(response.socket)}`);
        response.resume();
        response.on("end", () => resolve(log.join("; ")));
      },
    );
    request.on("error", (error: any) => resolve([...log, `error ${error.code}`].join("; ")));
    request.end();
  });
}

function get(agent: any, more: any = {}): Promise<string> {
  return new Promise((resolve) => {
    const request = https.get(
      { ...base, ca, port: port(httpsServer), agent, ...more } as any,
      (response: any) => {
        const seen = `${state(response.socket)} reused=${request.reusedSocket}`;
        response.resume();
        // Let the socket go back to its pool.
        response.on("end", () => setTimeout(resolve, 20, seen));
      },
    );
    request.on("error", (error: any) => setTimeout(resolve, 20, `error ${error.code}`));
  });
}

async function main() {
  for (const strict of [{}, { rejectUnauthorized: false }]) {
    for (const [peer, options] of [["trusted", { ca }], ["untrusted", {}], ["other host", { ca, servername: "example.com" }]] as [string, any][]) {
      for (const [name, check] of callbacks) {
        const label = `${JSON.stringify(strict)} ${peer}, ${name}:`;
        console.log("tls", label, await viaTls({ ...strict, ...options }, check));
        served = 0;
        console.log("https", label, await viaHttps({ ...strict, ...options }, check), "served", served);
      }
    }
  }
  console.log("no SNI:", await viaHttps({ ca, servername: "" }, () => undefined));

  // An Agent's callback that refuses is asked again for the next connection.
  let asked = 0;
  for (const keepAlive of [false, true]) {
    asked = served = 0;
    const agent = new https.Agent({ keepAlive, checkServerIdentity: () => (asked++, coded("E_NO")) } as any);
    const seen = [await get(agent), await get(agent), await get(agent)];
    console.log(`refusing Agent, keepAlive ${keepAlive}:`, seen.join(", "), "asked", asked, "served", served);
    agent.destroy();
  }
  // A pooled connection keeps its verdict, and a resumed session it accepted
  // needs no new one.
  for (const strict of [{}, { rejectUnauthorized: false }]) {
    for (const keepAlive of [true, false]) {
      asked = 0;
      const agent = new https.Agent({ keepAlive, checkServerIdentity: () => void asked++ } as any);
      const seen = [await get(agent, strict), await get(agent, strict)];
      console.log(`accepting Agent ${JSON.stringify(strict)}, keepAlive ${keepAlive}:`, seen.join(", "), "asked", asked);
      agent.destroy();
    }
    // A request's own callback judges a connection of its own, never a pooled one.
    const pool = new https.Agent({ keepAlive: true });
    const own = (value: any) => ({ ...strict, checkServerIdentity: () => value });
    const first = await get(pool, strict);
    console.log("own callback:", first, await get(pool, own(coded("E_OWN"))), await get(pool, own(undefined)));
    pool.destroy();
  }
  process.exit(0);
}

tlsServer.listen(0, "127.0.0.1", () => httpsServer.listen(0, "127.0.0.1", main));
