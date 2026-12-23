// The environment's proxy carries what the built-in `createConnection` opens for
// an Agent subclass, and not a socket the program opens itself.
import { readFileSync } from "node:fs";
import * as http from "node:http";
import * as https from "node:https";
import * as net from "node:net";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);
const listen = async (server: net.Server) => {
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  return (server.address() as net.AddressInfo).port;
};
const origin = http.createServer((req, res) => res.end(`plain ${req.url}`));
const secure = https.createServer(
  { key, cert },
  (req, res) => res.end(`secure ${req.url}`),
);
const originPort = await listen(origin);
const securePort = await listen(secure);

const seen: string[] = [];
const label = (text: string) =>
  text.replaceAll(String(originPort), "PORT").replaceAll(String(securePort), "TLS");
const proxy = net.createServer((client) => {
  client.on("error", () => {});
  client.once("data", (chunk) => {
    const [method, target] = chunk.toString("latin1").split(" ");
    seen.push(label(`${method} ${target}`));
    if (method !== "CONNECT") {
      client.end("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nfrom proxy");
      return;
    }
    if (target.startsWith("blocked")) {
      client.end("HTTP/1.1 403 Forbidden\r\n\r\n");
      return;
    }
    const upstream = net.connect(securePort, "127.0.0.1", () => {
      client.write("HTTP/1.1 200 Connection established\r\n\r\n");
      upstream.pipe(client);
      client.pipe(upstream);
    });
    upstream.on("error", () => client.destroy());
    client.on("close", () => upstream.destroy());
  });
});
const url = `http://127.0.0.1:${await listen(proxy)}`;
process.env.NODE_USE_ENV_PROXY = "1";
process.env.HTTP_PROXY = process.env.HTTPS_PROXY = url;
process.env.http_proxy = process.env.https_proxy = url;
process.env.NO_PROXY = process.env.no_proxy = "localhost";
const proxyEnv = process.env;

function ask(name: string, module: any, agent: any, options: any) {
  return new Promise<void>((resolve) => {
    const done = (text: string) => {
      console.log(`${name}: ${label(text)}; ${seen.splice(0).join(", ") || "direct"}`);
      setImmediate(resolve);
    };
    const req = module.get({ host: "127.0.0.1", path: "/x", agent, ...options }, (res: any) => {
      let text = "";
      res.on("data", (chunk: any) => (text += chunk));
      res.on("end", () => done(`${text}${req.reusedSocket ? " reused" : ""}`));
    });
    req.on("error", (error: any) => done(`error ${error.code}`));
  });
}

class Named extends http.Agent {
  getName(options: any): string {
    return `mine:${super.getName(options)}`;
  }
}
class Super extends http.Agent {
  createConnection(options: any, callback: any): any {
    // @ts-ignore
    return super.createConnection(options, callback);
  }
}
class Own extends http.Agent {
  createConnection(options: any): any {
    return net.connect(options.port, options.host);
  }
}
const plain = { port: originPort };
await ask("getName", http, new Named({ proxyEnv } as any), plain);
await ask("super", http, new Super({ proxyEnv } as any), plain);
await ask("no proxy", http, new Super({ proxyEnv } as any), {
  ...plain,
  host: "localhost",
  family: 4,
});
await ask("own socket", http, new Own(), plain);

class SecureNamed extends https.Agent {
  getName(options: any): string {
    return `mine:${super.getName(options)}`;
  }
}
const kept = new SecureNamed({ proxyEnv, keepAlive: true, ca: cert } as any);
const tls = { port: securePort, servername: "localhost" };
await ask("tunnel", https, kept, tls);
await ask("tunnel again", https, kept, tls);
await ask("tunnel, wrong name", https, kept, { ...tls, servername: "wrong.test" });
await ask("tunnel, no trust", https, new SecureNamed({ proxyEnv } as any), tls);
await ask("tunnel refused", https, kept, { ...tls, host: "blocked.test" });
kept.destroy();
class Stricter extends https.Agent {
  createConnection(options: any, callback: any): any {
    // @ts-ignore
    return super.createConnection(
      { ...options, checkServerIdentity: () => new Error("pinned") },
      callback,
    );
  }
}
await ask("tunnel, stricter", https, new Stricter({ proxyEnv, ca: cert } as any), tls);

proxy.close();
for (const server of [origin, secure]) {
  server.closeAllConnections();
  server.close();
}
