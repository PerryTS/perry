// The method an Agent answers with decides who connects, however the program
// put it there and whether or not the request names the Agent.
import { readFileSync } from "node:fs";
import http from "node:http";
import https from "node:https";
import * as net from "node:net";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);

async function check(scheme: string, module: any, server: any) {
  let connections = 0;
  server.on("connection", () => connections++);
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as net.AddressInfo).port;

  function ask(label: string, options: any) {
    return new Promise<void>((resolve) => {
      const before = connections;
      const done = (outcome: string) => {
        console.log(`${scheme} ${label}: ${outcome}, connections ${connections - before}`);
        setImmediate(resolve);
      };
      try {
        const target = { host: "127.0.0.1", port, rejectUnauthorized: false };
        const req = module.get({ ...target, ...options }, (res: any) => {
          res.resume();
          res.on("end", () => done(`status ${res.statusCode}`));
        });
        req.on("error", (error: any) => done(`error ${error.message}`));
      } catch (error: any) {
        done(`threw ${error.name} ${error.code ?? error.message}`);
      }
    });
  }

  const block = () => {
    throw new Error("blocked");
  };
  const names = ["addRequest", "createSocket", "createConnection"];
  const original = module.globalAgent;

  for (const name of names) {
    const owner = name in Object.getOwnPropertyDescriptors(module.Agent.prototype)
      ? module.Agent.prototype
      : http.Agent.prototype;
    const builtIn = owner[name];
    owner[name] = block;
    await ask(`patched ${name}, agent: false`, { agent: false });
    await ask(`patched ${name}, no agent`, {});
    await ask(`patched ${name}, new Agent`, { agent: new module.Agent() });
    module.globalAgent = new module.Agent();
    await ask(`patched ${name}, assigned globalAgent`, {});
    module.globalAgent = original;
    owner[name] = builtIn;
  }
  await ask("restored, agent: false", { agent: false });

  class Own extends module.Agent {
    constructor(options?: any) {
      super(options);
      (this as any).createConnection = block;
    }
  }
  module.globalAgent = new Own();
  await ask("subclass as globalAgent, no agent", {});
  await ask("subclass as globalAgent, agent: false", { agent: false });
  module.globalAgent = original;

  const ways: Record<string, (agent: any, name: string, value: any) => any> = {
    "assignment": (agent, name, value) => void (agent[name] = value),
    "Object.assign": (agent, name, value) => void Object.assign(agent, { [name]: value }),
    "defineProperty": (agent, name, value) => void Object.defineProperty(agent, name, { value }),
    "getter": (agent, name, value) =>
      void Object.defineProperty(agent, name, { get: () => value }),
    "Reflect.set": (agent, name, value) => void Reflect.set(agent, name, value),
    "setPrototypeOf": (agent, name, value) =>
      void Object.setPrototypeOf(agent, { __proto__: module.Agent.prototype, [name]: value }),
    "__proto__": (agent, name, value) =>
      void (agent.__proto__ = { __proto__: module.Agent.prototype, [name]: value }),
    "Object.create": (agent, name, value) => Object.create(agent, { [name]: { value } }),
    "Object.create of a hooked Agent": (agent, name, value) => {
      agent[name] = value;
      return Object.create(agent);
    },
  };
  const values: [string, any][] = [
    ["function", block],
    ["null", null],
    ["undefined", undefined],
    ["string", "text"],
  ];
  for (const [way, install] of Object.entries(ways)) {
    for (const name of [...names, "note"]) {
      for (const [kind, value] of values) {
        const plain = new module.Agent();
        const agent = install(plain, name, value) ?? plain;
        const label = `${way} ${name} ${kind}, reads back ${agent[name] === value}`;
        await ask(label, { agent });
      }
    }
  }

  await ask("Object.create of a plain Agent", { agent: Object.create(new module.Agent()) });
  const proxied = new module.Agent();
  proxied.createConnection = new Proxy(block, {});
  await ask("callable proxy", { agent: proxied });
  const removed = new module.Agent();
  removed.createConnection = block;
  delete removed.createConnection;
  await ask("deleted hook", { agent: removed });
  // The constructor's option is no hook.
  await ask("constructor option", { agent: new module.Agent({ createConnection: block }) });

  let opened = 0;
  const own = new module.Agent();
  Object.assign(own, {
    createConnection(...args: any[]) {
      opened++;
      return module.Agent.prototype.createConnection.apply(this, args);
    },
  });
  await ask("hook that connects", { agent: own });
  console.log(`${scheme} hook ran ${opened}`);
  server.close();
}

const answer = (_req: any, res: any) => res.end("ok");
await check("http", http, http.createServer({ keepAliveTimeout: 1 }, answer));
await check("https", https, https.createServer({ key, cert, keepAliveTimeout: 1 }, answer));
