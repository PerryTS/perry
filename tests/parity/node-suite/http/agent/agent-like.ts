// Agents that are not an `http.Agent`: Node asks them for the socket through
// `addRequest`, and refuses an object that has no such method.
import { EventEmitter } from "node:events";
import * as http from "node:http";
import * as net from "node:net";

let connections = 0;
const server = http.createServer((req, res) => res.end(`got ${req.url}`));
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
      http.get({ host: "127.0.0.1", port, path: "/like", agent }, (res) => {
        let text = "";
        res.on("data", (chunk) => (text += chunk));
        res.on("end", () => done(text));
      }).on("error", (error: any) => done(`error ${error.message}`));
    } catch (error: any) {
      done(`threw ${error.code}`);
    }
  });
}

await ask("addRequest", {
  addRequest(req: any, options: any) {
    console.log("asked for", options.host, options.port === port, options.path);
    req.onSocket(net.connect(options.port, options.host));
  },
});
await ask("late", {
  addRequest(req: any, options: any) {
    setTimeout(() => req.onSocket(net.connect(options.port, options.host)), 5);
  },
});
await ask("error", {
  addRequest(req: any) {
    req.onSocket(null, new Error("no route"));
  },
});
await ask("throws", {
  addRequest() {
    throw Object.assign(new Error("denied"), { code: "E_DENIED" });
  },
});
await ask("no addRequest", {
  createConnection: () => net.connect(port, "127.0.0.1"),
});
await ask("empty object", {});

// agent-base before 6: an EventEmitter whose `callback` finds the socket.
class LegacyBase extends EventEmitter {
  callback: (req: any, options: any) => Promise<any>;
  constructor(callback: (req: any, options: any) => Promise<any>) {
    super();
    this.callback = callback;
  }
  addRequest(req: any, options: any) {
    req._last = true;
    req.shouldKeepAlive = false;
    Promise.resolve(this.callback(req, { ...options })).then(
      (socket) => {
        if (typeof socket.addRequest === "function") {
          socket.addRequest(req, options);
        } else {
          req.onSocket(socket);
        }
      },
      (error) => req.emit("error", error),
    );
  }
}
await ask(
  "legacy",
  new LegacyBase(async (_req, options) => net.connect(options.port)),
);
await ask("delegated", new LegacyBase(async () => new http.Agent()));
await ask(
  "legacy error",
  new LegacyBase(async () => {
    throw new Error("legacy refused");
  }),
);

// agent-base 7: `createSocket` waits for `connect`, then `createConnection`
// hands the socket over.
class Base extends http.Agent {
  current: any;
  find: (options: any) => Promise<any>;
  constructor(find: (options: any) => Promise<any>) {
    super();
    this.find = find;
  }
  createSocket(req: any, options: any, callback: any) {
    this.find(options).then(
      (socket) => {
        if (socket instanceof http.Agent) {
          return (socket as any).addRequest(req, options);
        }
        this.current = socket;
        // @ts-ignore
        super.createSocket(req, options, callback);
      },
      (error) => callback(error),
    );
  }
  createConnection(): any {
    const socket = this.current;
    this.current = undefined;
    if (!socket) throw new Error("no socket from connect()");
    return socket;
  }
}
await ask("base", new Base(async (options) => net.connect(options.port)));
await ask("base agent", new Base(async () => new http.Agent()));
await ask(
  "base error",
  new Base(async () => {
    throw new Error("proxy refused");
  }),
);

server.closeAllConnections();
server.close();
