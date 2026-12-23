// What an Agent's own options say about the connection reaches it, on a plain
// Agent as on a subclass: Node connects with `{ ...options, ...agent.options }`.
import * as http from "node:http";
import * as net from "node:net";
import * as os from "node:os";

const answer = (name: string) => (req: any, res: any) =>
  res.end(`${name} from ${req.socket.remoteAddress} for ${req.headers.host.split(":")[0]}`);
const one = http.createServer(answer("one"));
const two = http.createServer(answer("two"));
const pipe = http.createServer(answer("pipe"));
const silent = http.createServer(() => {});
const pipeName = process.platform === "win32"
  ? `\\\\.\\pipe\\perry-agent-${process.pid}`
  : `${os.tmpdir()}/perry-agent-${process.pid}.sock`;
const listen = (server: http.Server) =>
  new Promise<number>((resolve) =>
    server.listen(0, "127.0.0.1", () => resolve((server.address() as net.AddressInfo).port)),
  );
const port = await listen(one);
const other = await listen(two);
const silentPort = await listen(silent);
await new Promise<void>((resolve) => pipe.listen(pipeName, resolve));

function lookup(label: string, refuse = false) {
  return (host: string, options: any, callback: any) => {
    console.log("  lookup", label, host, options.family);
    if (refuse) callback(new Error(`${label} refused`));
    else if (options.all) callback(null, [{ address: "127.0.0.1", family: 4 }]);
    else callback(null, "127.0.0.1", 4);
  };
}
class Sub extends http.Agent {
  createConnection(options: any, callback: any): any {
    // @ts-ignore
    return super.createConnection(options, callback);
  }
}

function ask(label: string, agent: http.Agent, options: any = {}) {
  return new Promise<void>((resolve) => {
    const done = (text: string) => {
      console.log(`${label}: ${text}`);
      resolve();
    };
    const req = http.get({ host: "127.0.0.1", port, agent, ...options }, (res) => {
      let text = "";
      res.on("data", (chunk) => (text += chunk));
      res.on("end", () => done(text));
    });
    req.on("timeout", () => {
      console.log("  timeout");
      req.destroy();
    });
    req.on("error", (error: any) => done(`error ${error.message}`));
  });
}
function changed(agent: any, options: any) {
  Object.assign(agent.options, options);
  return agent;
}

for (const Agent of [http.Agent, Sub]) {
  console.log(Agent === Sub ? "subclass" : "http.Agent");
  const host = { host: "name.test" };
  await ask("lookup", new Agent({ lookup: lookup("agent") } as any), host);
  await ask("lookup refuses", new Agent({ lookup: lookup("agent", true) } as any), host);
  await ask(
    "lookup of both",
    new Agent({ lookup: lookup("agent", true) } as any),
    { ...host, lookup: lookup("request") },
  );
  await ask("lookup, family", new Agent({ lookup: lookup("agent"), family: 4 } as any), host);
  await ask("host", new Agent({ host: "127.0.0.1" }), host);
  await ask("port", new Agent({ port: other }));
  await ask("socketPath", new Agent({ socketPath: pipeName } as any));
  await ask("timeout", new Agent({ timeout: 40 }), { port: silentPort });
  await ask("timeout of both", new Agent({ timeout: 60000 }), { port: silentPort, timeout: 40 });
  await ask("option set later", changed(new Agent(), { port: other }));
  const replaced: any = new Agent();
  replaced.options = { lookup: lookup("replaced", true), path: null };
  await ask("options replaced", replaced, host);

  // The Agent's options are read when the request's turn comes.
  const agent: any = new Agent({ maxSockets: 1 });
  const once = { ...host, headers: { connection: "close" }, lookup: lookup("request") };
  const first = ask("first", agent, once);
  const second = ask("queued", agent, once);
  agent.options.lookup = lookup("while queued", true);
  await Promise.all([first, second]);
  agent.destroy();
}

for (const server of [one, two, pipe, silent]) {
  server.closeAllConnections();
  server.close();
}
