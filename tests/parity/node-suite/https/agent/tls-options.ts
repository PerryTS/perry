// The TLS options of an Agent or a request that shape its connection: the
// client certificate, the protocol versions and a ready SecureContext.
import { readFileSync } from "node:fs";
import * as https from "node:https";
import * as net from "node:net";
import * as tls from "node:tls";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);
const answer = (req: any, res: any) => res.end(`${req.socket.getProtocol()}`);
const server = https.createServer({ key, cert }, answer);
const listen = (server: https.Server) =>
  new Promise<number>((resolve) =>
    server.listen(0, "127.0.0.1", () => resolve((server.address() as net.AddressInfo).port)),
  );
const port = await listen(server);
// Answers with the name in the certificate the client sent.
const strict = tls.createServer({ key, cert, ca: cert, requestCert: true }, (socket) => {
  const name = socket.getPeerCertificate().subject?.CN;
  socket.once("data", () =>
    socket.end(`HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nclient ${name}`),
  );
});
strict.on("tlsClientError", () => {});
const strictPort = await listen(strict as any);

function ask(label: string, options: any) {
  return new Promise<void>((resolve) => {
    const req = https.get({ host: "127.0.0.1", port, ...options }, (res) => {
      let text = "";
      res.on("data", (chunk) => (text += chunk));
      res.on("end", () => {
        console.log(`${label}: ${text}`);
        setImmediate(resolve);
      });
    });
    req.on("error", (error: any) => {
      console.log(`${label}: ${error.code}`);
      setImmediate(resolve);
    });
  });
}

const cases: [string, any][] = [
  ["maxVersion", { ca: cert, maxVersion: "TLSv1.2" }],
  ["minVersion", { ca: cert, minVersion: "TLSv1.3" }],
  ["secureContext", { secureContext: tls.createSecureContext({ ca: cert }) }],
  ["secureContext that trusts nothing", { secureContext: tls.createSecureContext({}) }],
];
for (const [label, options] of cases) {
  await ask(`agent, ${label}`, { agent: new https.Agent(options) });
  await ask(`request, ${label}`, { agent: new https.Agent(), ...options });
}
{
  const own = { ca: cert, key, cert };
  await ask("agent, key and cert", { port: strictPort, agent: new https.Agent(own) });
  await ask("request, key and cert", { port: strictPort, agent: new https.Agent(), ...own });
}
{
  // A socket opened with other TLS options does not carry the request.
  const agent = new https.Agent({ keepAlive: true, ca: cert });
  await ask("TLS 1.3, kept alive", { agent });
  await ask("TLS 1.2, same agent", { agent, maxVersion: "TLSv1.2" });
  agent.destroy();
}
{
  // TLS over a socket that is already connected has no use for a port.
  class Tunnel extends https.Agent {
    createConnection(options: any): any {
      const socket = net.connect(port, "127.0.0.1");
      return tls.connect({ ...options, host: undefined, port: undefined, socket });
    }
  }
  await ask("over a socket", { agent: new Tunnel({ ca: cert }), servername: "localhost" });
}
strict.close();
server.closeAllConnections();
server.close();
