// A `createConnection` patched on `http.Agent.prototype` decides about every
// Agent's connections, including the one-off Agent of `agent: false`.
import * as http from "node:http";
import * as net from "node:net";

let connections = 0;
const server = http.createServer((_req, res) => res.end("answered"));
server.on("connection", () => connections++);
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;

function ask(label: string, agent: any) {
  return new Promise<void>((resolve) => {
    const before = connections;
    const done = (outcome: string) => {
      console.log(`${label}: ${outcome}, connections ${connections - before}`);
      resolve();
    };
    try {
      http.get({ host: "127.0.0.1", port, agent }, (res) => {
        res.resume();
        res.on("end", () => done(`status ${res.statusCode}`));
      }).on("error", (error: any) => done(`error ${error.message}`));
    } catch (error: any) {
      done(`threw ${error.message}`);
    }
  });
}

const proto = http.Agent.prototype as any;
const original = proto.createConnection;
proto.createConnection = () => {
  throw new Error("blocked address");
};
await ask("new Agent", new http.Agent());
await ask("agent: false", false);
proto.createConnection = original;
server.closeAllConnections();
server.close();
