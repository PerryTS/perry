// An Agent subclass that overrides `createConnection` is the one that
// connects. Every outcome of the method reaches the request, and none of them
// makes the request connect by itself.
import * as http from "node:http";
import * as net from "node:net";

let connections = 0;
const server = http.createServer((req, res) => {
  let body = "";
  req.on("data", (chunk) => (body += chunk));
  req.on("end", () => res.end(`${req.method} ${req.url} ${body}`));
});
server.on("connection", () => connections++);
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;

type Connect = (agent: any, options: any, callback: any) => any;
class Custom extends http.Agent {
  connect: Connect;
  constructor(connect: Connect, options?: http.AgentOptions) {
    super(options);
    this.connect = connect;
  }
  createConnection(options: any, callback: any): any {
    return this.connect(this, options, callback);
  }
}

function ask(label: string, agent: any, options: any = {}, body?: string) {
  return new Promise<void>((resolve) => {
    const before = connections;
    const done = (outcome: string) => {
      console.log(`${label}: ${outcome}, connections ${connections - before}`);
      resolve();
    };
    try {
      const req = http.request(
        { host: "127.0.0.1", port, path: "/x", agent, ...options },
        (res) => {
          let text = "";
          res.on("data", (chunk) => (text += chunk));
          res.on("end", () => done(`${res.statusCode} ${text}`));
        },
      );
      req.on("error", (error: any) =>
        done(`error ${error?.code ?? ""} ${error?.message ?? error}`)
      );
      req.end(body);
    } catch (error: any) {
      done(`threw ${error.message}`);
    }
  });
}

const dial = () => net.connect(port, "127.0.0.1");

await ask("returned", new Custom((agent, options, callback) => {
  console.log("this:", agent instanceof Custom, options.agent === agent);
  console.log("options:", options.host, options.port === port, options.path);
  console.log("callback:", typeof callback, options.keepAlive);
  return dial();
}));
await ask("body", new Custom(dial), { method: "POST" }, "payload");
await ask("callback", new Custom((_agent, _options, callback) => {
  setTimeout(() => callback(null, dial()), 5);
}));
await ask("both", new Custom((_agent, _options, callback) => {
  const socket = dial();
  callback(null, socket);
  return socket;
}));
await ask("thrown", new Custom(() => {
  throw new Error("blocked address");
}));
await ask("callback error", new Custom((_agent, _options, callback) => {
  callback(new Error("refused by the filter"));
}));
await ask("late error", new Custom((_agent, _options, callback) => {
  setTimeout(() => callback(new Error("refused later")), 5);
}));
await ask("super", new class extends http.Agent {
  createConnection(options: any, callback: any): any {
    console.log("super.createConnection for", options.host);
    return super.createConnection(options, callback);
  }
}());
const refused = net.createServer();
await new Promise<void>((resolve) => refused.listen(0, "127.0.0.1", resolve));
const closed = (refused.address() as net.AddressInfo).port;
await new Promise<void>((resolve) => refused.close(() => resolve()));
await new Promise<void>((resolve) => {
  const agent = new Custom(() => net.connect(closed, "127.0.0.1"));
  http.get({ host: "127.0.0.1", port, agent }, () => console.log("answered"))
    .on("error", (error: any) => {
      console.log("failed socket:", error.code, error.port === closed);
      resolve();
    });
});

// Neither a socket nor a callback: the request waits, it does not connect.
{
  const before = connections;
  const req = http.get({
    host: "127.0.0.1",
    port,
    agent: new Custom(() => undefined),
  });
  req.on("response", () => console.log("answered"));
  req.on("error", () => {});
  await new Promise((resolve) => setTimeout(resolve, 60));
  console.log("no socket: connections", connections - before);
  req.destroy();
}

// The method is called while the request is constructed, before end().
{
  let called = false;
  const agent = new Custom(() => {
    called = true;
    return dial();
  });
  const req = http.request({ host: "127.0.0.1", port, agent });
  console.log("called by request():", called);
  await new Promise((resolve) => setTimeout(resolve, 30));
  await new Promise<void>((resolve) => {
    req.on("response", (res) => res.resume().on("end", () => {
      console.log("late end:", res.statusCode);
      resolve();
    }));
    req.end();
  });
}

// `createConnection` on the prototype and on the global agent.
{
  const original = http.globalAgent.createConnection;
  (http.globalAgent as any).createConnection = function (
    this: any,
    options: any,
    callback: any,
  ) {
    console.log("global agent:", this === http.globalAgent);
    return original.call(this, options, callback);
  };
  await ask("globalAgent", undefined);
  delete (http.globalAgent as any).createConnection;
  const proto = http.Agent.prototype as any;
  const inherited = proto.createConnection;
  proto.createConnection = function (options: any, callback: any) {
    console.log("patched prototype");
    return inherited.call(this, options, callback);
  };
  await ask("plain agent", new http.Agent());
  proto.createConnection = inherited;
}

// The request option, with an error it throws and one it hands over.
await ask("option", undefined, { createConnection: dial });
await ask("option callback", undefined, {
  createConnection: (_options: any, callback: any) => {
    setTimeout(() => callback(null, dial()), 5);
  },
});
await ask("option thrown", undefined, {
  createConnection: () => {
    throw new Error("option blocked");
  },
});
await ask("option error", undefined, {
  createConnection: (_options: any, callback: any) =>
    callback(new Error("option refused")),
});

server.closeAllConnections();
server.close();
