// The options of a secure context mean the same in every client: `tls.connect`,
// `https.request` and `http2.connect`. A given `secureContext` replaces those of
// the connection, all of them; without one they make a context.
import tls from "node:tls";
import https from "node:https";
import http2 from "node:http2";
import net from "node:net";
import { readFileSync } from "node:fs";

const fixture = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixture));
const cert = readFileSync(new URL("localhost-cert.pem", fixture));
const listen = (server: any) =>
  new Promise<number>((resolve) => {
    server.listen(0, "127.0.0.1", () => resolve(server.address().port));
  });

const server = http2.createSecureServer({ key, cert, allowHTTP1: true }, (req: any, res: any) => {
  const socket = req.stream?.session?.socket ?? req.socket;
  res.end(socket.getProtocol());
});
server.on("tlsClientError", () => {});
server.on("sessionError", () => {});
const port = await listen(server);

let tunnels = 0;
const proxy = net.createServer((client) => {
  client.on("error", () => {});
  client.once("data", () => {
    tunnels += 1;
    const peer = net.connect(port, "127.0.0.1", () => {
      client.write("HTTP/1.1 200 Connection established\r\n\r\n");
      peer.pipe(client);
      client.pipe(peer);
    });
    peer.on("error", () => client.destroy());
    client.on("close", () => peer.destroy());
  });
});
const proxyUrl = `http://127.0.0.1:${await listen(proxy)}`;

const base = { host: "127.0.0.1", port, servername: "localhost" };
type Ask = (options: any, done: (answer: string) => void) => any;
const get: Ask = (options, done) =>
  https
    .get({ ...base, ...options }, (res) => res.on("data", (text) => done(String(text))))
    .on("error", (error: any) => done(error.code));
const clients: Record<string, Ask> = {
  tls: (options, done) => {
    const socket = tls.connect({ ...base, ...options }, () => {
      done(`${socket.getProtocol()} ${socket.alpnProtocol}`);
      socket.destroy();
    });
    socket.on("error", (error: any) => done(error.code));
  },
  https: (options, done) => get({ ...options, agent: false }, done),
  agent: (options, done) => get({ agent: new https.Agent(options) }, done),
  tunnel: (options, done) => {
    process.env.NODE_USE_ENV_PROXY = "1";
    process.env.HTTPS_PROXY = proxyUrl;
    const before = tunnels;
    get({ agent: new https.Agent({ ...options, proxyEnv: process.env }) }, (answer) => {
      delete process.env.NODE_USE_ENV_PROXY;
      delete process.env.HTTPS_PROXY;
      const tunneled = tunnels > before;
      done(answer.startsWith("TLS") ? `${answer} tunneled ${tunneled}` : answer);
    });
  },
  http2: (options, done) => {
    const session = http2.connect(`https://localhost:${port}`, options);
    session.on("error", (error: any) => done(error.code));
    const req = session.request({ ":path": "/" });
    req.on("error", () => {});
    req.on("data", (text) => {
      done(String(text));
      session.destroy();
    });
    req.end();
  },
};
const ask = async (label: string, options: any) => {
  for (const [name, client] of Object.entries(clients)) {
    const answer = await new Promise<string>((resolve) => {
      try {
        client(options, resolve);
      } catch (error: any) {
        resolve(`throws ${error.code}`);
      }
    });
    console.log(`${label}, ${name}: ${answer}`);
  }
};

const ca = cert;
await ask("no limit", { ca });
await ask("maxVersion", { ca, maxVersion: "TLSv1.2" });
await ask("minVersion", { ca, minVersion: "TLSv1.3" });
await ask("secureProtocol", { ca, secureProtocol: "TLSv1_2_method" });
await ask("no version left", { ca, maxVersion: "TLSv1.1" });

const context = (options: object) => tls.createSecureContext(options as any);
await ask("context without ca", { ca, secureContext: context({}) });
await ask("context with ca", { ca: [], secureContext: context({ ca }) });
await ask("context at 1.2", {
  minVersion: "TLSv1.3",
  secureContext: context({ ca, maxVersion: "TLSv1.2" }),
});
await ask("context without limit", { maxVersion: "TLSv1.2", secureContext: context({ ca }) });
await ask("context and an unread version", { maxVersion: "x", secureContext: context({ ca }) });
await ask("falsy context", { ca, maxVersion: "TLSv1.2", secureContext: null });
await ask("context with ALPN", { secureContext: context({ ca, ALPNProtocols: ["http/1.1"] }) });

const newest = tls.DEFAULT_MAX_VERSION;
(tls as any).DEFAULT_MAX_VERSION = "TLSv1.2";
await ask("default at 1.2", { ca });
const made = context({ ca });
(tls as any).DEFAULT_MAX_VERSION = newest;
await ask("context made at 1.2", { secureContext: made });

await ask("spread context", { secureContext: { ...context({ ca, maxVersion: "TLSv1.2" }) } });

// A `secureContext` that is none must not leave the default roots in place of `ca`.
const invalid = [{}, { ca }, { context: {} }, 1, true, "x"].map((secureContext) => ({ secureContext }));
const conflict = { maxVersion: "TLSv1.2", secureProtocol: "TLS_method" };
for (const options of [{ maxVersion: "x" }, conflict, ...invalid]) {
  for (const name of ["tls", "https", "http2"]) {
    try {
      clients[name]({ ca, ...options }, () => {});
      console.log(`${name}: no error`);
    } catch (error: any) {
      console.log(`${name}: throws ${error.code}`);
    }
  }
}

// An Agent keeps connections and sessions made under other limits apart.
{
  const agent = new https.Agent({ keepAlive: true, ca });
  const versions = [undefined, "TLSv1.2", undefined, "TLSv1.2"];
  for (const maxVersion of versions) {
    const reused = await new Promise<string>((resolve) => {
      const req = https.get({ ...base, agent, maxVersion } as any, (res) => {
        let text = "";
        res.on("data", (chunk) => (text += chunk));
        res.on("end", () => setImmediate(resolve, `${text} reused ${req.reusedSocket}`));
      });
    });
    console.log(`agent, ${maxVersion}: ${reused}`);
  }
  agent.destroy();
}
process.exit();
