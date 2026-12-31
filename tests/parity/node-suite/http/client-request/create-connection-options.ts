import http from "node:http";
import https from "node:https";
import net from "node:net";
import { rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// The options a createConnection function gets are the socket's: the path of the request is not there.
const pipe = process.platform === "win32";
const local = pipe
  ? `\\\\.\\pipe\\create-connection-${process.pid}`
  : join(tmpdir(), `create-connection-${process.pid}.sock`);
if (!pipe) rmSync(local, { force: true });

const KEYS = "path socketPath localAddress family host servername ALPNProtocols rejectUnauthorized ca".split(" ");
const show = (options: any) =>
  KEYS.filter((key) => key in options)
    .map((key) => `${key}=${String(options[key]).replace(local, "LOCAL")}`)
    .join(" ");

const tcp = http.createServer((request, response) => response.end(`tcp ${request.url}`));
const unix = http.createServer((request, response) => response.end(`local ${request.url}`));
await new Promise<void>((resolve) => tcp.listen(0, "127.0.0.1", resolve));
await new Promise<void>((resolve) => unix.listen(local, resolve));
const { port } = tcp.address() as net.AddressInfo;
const at = { port, host: "127.0.0.1" };

const run = (name: string, start: (connect: any) => http.ClientRequest) =>
  new Promise<void>((resolve) => {
    const request = start((options: any) => {
      console.log(name, "options:", show(options));
      return net.connect(options);
    });
    request.on("error", (error: NodeJS.ErrnoException) => {
      console.log(name, "error", error.code);
      resolve();
    });
    request.on("response", (response) => {
      let body = "";
      response.on("data", (chunk) => (body += chunk));
      response.on("end", () => {
        console.log(name, response.statusCode, body);
        resolve();
      });
    });
    request.end();
  });

await run("request", (createConnection) => http.request({ ...at, path: "/a?b=1", createConnection }));
await run("default path", (createConnection) => http.request({ ...at, createConnection }));
await run("url", (createConnection) =>
  http.request(`http://127.0.0.1:${port}/u`, { createConnection }),
);
await run("local address", (createConnection) =>
  http.request({ ...at, path: "/l", localAddress: "127.0.0.1", family: 4, createConnection }),
);
await run("socket path", (createConnection) =>
  http.request({ socketPath: local, path: "/s", createConnection }),
);
await run("no agent", (createConnection) =>
  http.request({ ...at, path: "/n", agent: false, createConnection }),
);
await run("agent property", (connect) => {
  const agent: any = new http.Agent();
  agent.createConnection = connect;
  return http.request({ ...at, path: "/p", agent });
});
await run("agent method", (connect) => {
  class Own extends http.Agent {
    createConnection(options: any): any {
      return connect(options);
    }
  }
  return http.request({ ...at, path: "/m", agent: new Own() });
});
await run("agent socket path", (connect) => {
  const agent: any = new http.Agent({ socketPath: local } as any);
  agent.createConnection = connect;
  return http.request({ path: "/as", agent });
});

// Without a function of the program's.
await run("own socket path", () => http.request({ socketPath: local, path: "/o" }));
await run("own socket path, no agent", () =>
  http.request({ socketPath: local, path: "/of", agent: false }),
);
await run("own socket path, twice", () =>
  http.request({ socketPath: local, path: "/o2", agent: new http.Agent({ keepAlive: true }) }),
);
await run("missing socket path", () => http.request({ socketPath: `${local}.none`, path: "/x" }));

await new Promise<void>((resolve) => {
  const createConnection: any = (options: any) => {
    console.log("https options:", show(options));
    const socket = new net.Socket();
    setImmediate(() => socket.destroy(Object.assign(new Error("stop"), { code: "STOP" })));
    return socket;
  };
  const request = https.request({
    ...at,
    path: "/h",
    servername: "name.test",
    ALPNProtocols: ["http/1.1"],
    rejectUnauthorized: false,
    ca: "authority",
    createConnection,
  });
  request.on("error", () => resolve());
  request.end();
});
http.globalAgent.destroy();
tcp.closeAllConnections();
unix.closeAllConnections();
tcp.close();
unix.close();
