// Node refuses the peer when `checkServerIdentity` returns ANY truthy value
// (`if (verifyError)` in lib/internal/tls/wrap.js, onConnectSecure), and the
// 'error' listener gets that very value. With `rejectUnauthorized: false` it
// only records the refusal. tls.connect, https.request and https.Agent.
import https from "node:https";
import tls from "node:tls";
import { readFileSync } from "node:fs";

const fixture = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixture));
const cert = readFileSync(new URL("localhost-cert.pem", fixture));

class Refused extends Error {
  code = "SUBCLASS";
}
const results: [string, any][] = [
  ["undefined", undefined],
  ["null", null],
  ["false", false],
  ["zero", 0],
  ["empty string", ""],
  ["Error", Object.assign(new Error("plain"), { code: "PLAIN" })],
  ["Error without message", new Error()],
  ["Error subclass", new Refused("subclass")],
  ["string", "refused"],
  ["true", true],
  ["object", {}],
  ["object with message", { message: "look-alike", code: "LOOKALIKE" }],
];

let secrets = 0;
const tlsServer = tls.createServer({ key, cert }, (socket) => {
  socket.on("error", () => {});
  socket.on("data", () => secrets++);
});
let served = 0;
const httpsServer = https.createServer({ key, cert }, (_request, response) => {
  served++;
  response.end("ok");
});
for (const server of [tlsServer, httpsServer]) server.on("tlsClientError", () => {});

const port = (server: any) => server.address().port;
const state = (socket: any) => `${socket.authorized} ${socket.authorizationError}`;
const base = { host: "127.0.0.1", servername: "localhost", ca: cert };

function viaTls(check: () => any, value: any, more: any): Promise<string> {
  return new Promise((resolve) => {
    let seen = "";
    const socket: any = tls.connect({ ...base, ...more, port: port(tlsServer), checkServerIdentity: check } as any);
    // Queued before the peer is verified: a refused peer must not get it.
    socket.write("secret");
    socket.on("secureConnect", () => {
      seen = `accepted ${state(socket)}`;
      // Let the server read the secret of an accepted connection.
      setTimeout(() => socket.destroy(), 30);
    });
    socket.on("error", (error: any) => {
      seen = `refused same=${error === value} ${state(socket)}`;
    });
    socket.on("close", () => setTimeout(() => resolve(seen), 30));
  });
}

function viaHttps(check: () => any, value: any, more: any, agentOption: boolean): Promise<string> {
  return new Promise((resolve) => {
    const options: any = { ...base, ...more, port: port(httpsServer), agent: false };
    if (agentOption) options.agent = new https.Agent({ checkServerIdentity: check } as any);
    else options.checkServerIdentity = check;
    const request = https.request(options, (response: any) => {
      const seen = `accepted ${state(response.socket)}`;
      response.resume();
      response.on("end", () => resolve(seen));
    });
    request.on("error", (error: any) => resolve(`refused same=${error === value}`));
    request.end();
  });
}

async function main() {
  for (const more of [{}, { rejectUnauthorized: false }]) {
    for (const [name, value] of results) {
      const check = () => value;
      secrets = served = 0;
      console.log(`tls.connect ${JSON.stringify(more)} ${name}:`, await viaTls(check, value, more), "data", secrets);
      console.log(`https.request ${JSON.stringify(more)} ${name}:`, await viaHttps(check, value, more, false), "served", served);
      served = 0;
      console.log(`https.Agent ${JSON.stringify(more)} ${name}:`, await viaHttps(check, value, more, true), "served", served);
    }
  }
  // A throw is uncaught in Node. What happens to the connection after that
  // depends on timing in Node, so only the uncaught error is printed.
  const throwing = (start: () => void) =>
    new Promise<void>((resolve) => {
      process.once("uncaughtException", (error) => {
        console.log("uncaught", error.message);
        setTimeout(resolve, 50);
      });
      start();
    });
  const check = () => {
    throw new Error("from callback");
  };
  await throwing(() => {
    const socket = tls.connect({ ...base, port: port(tlsServer), checkServerIdentity: check } as any);
    socket.on("error", () => {});
  });
  await throwing(() => {
    const request = https.request(
      { ...base, port: port(httpsServer), agent: false, checkServerIdentity: check } as any,
      (response: any) => response.resume(),
    );
    request.on("error", () => {});
    request.end();
  });
  process.exit(0);
}

tlsServer.listen(0, "127.0.0.1", () => httpsServer.listen(0, "127.0.0.1", main));
