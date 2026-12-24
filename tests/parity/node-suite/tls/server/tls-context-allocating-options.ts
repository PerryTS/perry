import tls from "node:tls";
import { readFileSync } from "node:fs";

const fixtures = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixtures)).toString();
const cert = readFileSync(new URL("localhost-cert.pem", fixtures)).toString();
const replacement = readFileSync(new URL("api-local-cert.pem", fixtures)).toString();
let kept: any[] = [];
function churn() {
  kept = [];
  for (let i = 0; i < 2000; i++) kept.push({ i, text: "churn " + i });
}
// Every option is a getter that allocates and returns a new value.
function options(values: any) {
  const all: any = {
    key, cert, ticketKeys: "keys", sessionTimeout: 100, minVersion: "TLSv1.2", ...values,
  };
  const out: any = {};
  for (const name of Object.keys(all)) {
    Object.defineProperty(out, name, {
      enumerable: true,
      get() {
        churn();
        const value = all[name];
        if (name === "ticketKeys") return Buffer.alloc(48, 7);
        if (Array.isArray(value)) return value.slice();
        return typeof value === "string" ? (" " + value).slice(1) : value;
      },
    });
  }
  return out;
}
const serverOptions = options({
  ALPNProtocols: ["a"],
  SNICallback(name: string, done: any) {
    churn();
    if (name === "x.sni") done(null, tls.createSecureContext(options({ cert: replacement })));
    else done(null, undefined);
  },
});
const server: any = tls.createServer(serverOptions, (socket: any) => socket.end());
function connect(servername: string) {
  return new Promise<void>(resolve => {
    const client = tls.connect({
      host: "127.0.0.1", port: server.address().port, servername,
      rejectUnauthorized: false, ALPNProtocols: ["a"],
    });
    client.on("secureConnect", () =>
      console.log(servername, client.getPeerCertificate().subject.CN, client.alpnProtocol));
    client.on("error", (e: any) => console.log(servername, "error", e.code));
    client.on("close", () => resolve());
    client.resume();
  });
}
server.listen(0, "127.0.0.1", async () => {
  await connect("first.local");
  await connect("x.sni");
  server.setSecureContext(options({ cert: replacement, ca: [cert] }));
  console.log("keys", server.getTicketKeys()[0]);
  await connect("second.local");
  server.addContext("*.example", options({ cert: replacement }));
  await connect("api.example");
  const data = server._getServerData();
  server.setTicketKeys(Buffer.alloc(48, 9));
  server._setServerData({ get ticketKeys() { churn(); return data.ticketKeys; } });
  console.log("restored", server.getTicketKeys()[47]);
  await connect("third.local");
  console.log("kept", kept.length);
  server.close();
});
