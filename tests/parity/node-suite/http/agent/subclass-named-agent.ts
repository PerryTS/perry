// `class Agent extends http.Agent`: the name of the parent, as in agent-base.
import * as http from "node:http";
import * as https from "node:https";
import * as net from "node:net";

const current = Symbol("current");
class Agent extends http.Agent {
  [current]: any;
  constructor(options?: any) {
    super(options);
    this[current] = undefined;
  }
  async connect(options: any): Promise<any> {
    return net.connect(options.port, "127.0.0.1");
  }
  createSocket(req: any, options: any, callback: any) {
    Promise.resolve()
      .then(() => this.connect(options))
      .then((socket) => {
        this[current] = socket;
        (super.createSocket as any)(req, options, callback);
      }, callback);
  }
  createConnection(): any {
    console.log("createConnection");
    return this[current];
  }
}
const Secure = (() => {
  class Agent extends https.Agent {}
  return Agent;
})();

const agent: any = new Agent({ keepAlive: true, maxSockets: 1 });
console.log(agent instanceof http.Agent, agent.maxSockets, agent.keepAlive, typeof agent.addRequest);
const secure: any = new Secure({ maxSockets: 3 });
console.log(secure instanceof https.Agent, secure.maxSockets, secure.protocol, secure.defaultPort);

const server = http.createServer((req, res) => res.end(`got ${req.url}`));
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;
const get = (path: string, agent: any) =>
  new Promise<string>((resolve) => {
    http
      .get({ host: "127.0.0.1", port, path, agent }, (res) => {
        let text = "";
        res.on("data", (chunk) => (text += chunk));
        res.on("end", () => resolve(text));
      })
      .on("error", (error) => resolve(`error ${error.message}`));
  });
// Only open sockets count against maxSockets, and an async createSocket has
// none yet: each request gets a connection.
for (const each of [agent, new Agent({ keepAlive: true, maxFreeSockets: 3 })]) {
  const lines = await Promise.all(["/a", "/b", "/c"].map((path) => get(path, each)));
  for (const line of lines) console.log(line);
  each.destroy();
}
server.close();
