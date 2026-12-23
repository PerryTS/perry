// The socket an Agent subclass gives a request, outside the plain exchange: it
// fails before `end()`, arrives late or leaves the pool early.
import * as http from "node:http";
import * as net from "node:net";

const held: http.ServerResponse[] = [];
const server = http.createServer((req, res) => {
  if (req.url === "/hold") return void held.push(res);
  let body = "";
  req.on("data", (chunk) => (body += chunk));
  req.on("end", () => res.end(`${req.method} ${req.url} ${body}`));
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;
const turn = () => new Promise((resolve) => setTimeout(resolve, 20));

function read(req: http.ClientRequest) {
  return new Promise<string>((resolve) => {
    req.on("response", (res) => {
      let text = "";
      res.on("data", (chunk) => (text += chunk));
      res.on("end", () => setImmediate(() => resolve(text)));
    });
    req.on("error", (error: any) => resolve(`error ${error.code}`));
  });
}

{
  // Nobody listens on the port, and the request never ends.
  const closed = net.createServer();
  await new Promise<void>((resolve) => closed.listen(0, "127.0.0.1", resolve));
  const free = (closed.address() as net.AddressInfo).port;
  await new Promise<void>((resolve) => closed.close(() => resolve()));
  class Opens extends http.Agent {
    createConnection(options: any): any {
      return net.connect(options.port, options.host);
    }
  }
  const agent = new Opens({ maxSockets: 1 });
  const fail = (action: (socket: any) => void, to: number) =>
    new Promise<void>((resolve) => {
      const req = http.request({ host: "127.0.0.1", port: to, agent });
      req.on("socket", action);
      req.on("error", (error: any) => console.log("before end:", error.code));
      req.on("close", () => {
        console.log("closed");
        resolve();
      });
    });
  await fail(() => {}, free);
  await fail((socket) => {
    socket.on("connect", () => socket.destroy(new Error("cut")));
  }, port);
  await fail((socket) => socket.on("connect", () => socket.destroy()), port);
  console.log(await read(http.get({ host: "127.0.0.1", port, agent })));
}
{
  // The request is over when its connection opens.
  let opened: any;
  class Late extends http.Agent {
    createConnection(options: any, callback: any): any {
      const socket = net.connect(options.port, options.host);
      setTimeout(() => callback(null, (opened = socket)), 10);
    }
  }
  const req = http.request({ host: "127.0.0.1", port, agent: new Late() });
  req.on("error", () => {});
  req.destroy();
  await turn();
  await turn();
  console.log("late destroyed:", opened.destroyed);
}
{
  // `removeSocket` gives the slot to the next request at once, and once.
  let opened = 0;
  class Counting extends http.Agent {
    createConnection(options: any): any {
      opened++;
      return net.connect(options.port, options.host);
    }
  }
  const agent = new Counting({ keepAlive: true, maxSockets: 1 });
  const options = { host: "127.0.0.1", port, agent };
  const first = http.get({ ...options, path: "/hold" });
  const one = read(first);
  const two = read(http.get({ ...options, path: "/2" }));
  const three = read(http.get({ ...options, path: "/hold" }));
  while (held.length < 1) await turn();
  console.log("opened:", opened);
  const socket = first.socket as any;
  (agent as any).removeSocket(socket, { host: "127.0.0.1", port });
  console.log("opened:", opened, "removed destroyed:", socket.destroyed);
  console.log(await two);
  while (held.length < 2) await turn();
  const four = read(http.get({ ...options, path: "/4" }));
  held[0].end("held 1");
  console.log(await one);
  await turn();
  console.log("opened with one held:", opened);
  held[1].end("held 2");
  console.log(await three);
  console.log(await four, opened);
  agent.destroy();
}
{
  // `emit` takes each once listener off as it runs.
  class Silent extends http.Agent {
    addRequest(): any {}
  }
  const req: any = http.request(
    { host: "127.0.0.1", port, agent: new Silent() },
    (res: any) => console.log("callback:", res),
  );
  req.once("custom", (depth: number) => {
    console.log("first", depth, req.listenerCount("custom"));
    if (depth === 0) req.emit("custom", 1);
  });
  req.once("custom", (depth: number) => console.log("second", depth));
  console.log(req.emit("custom", 0), req.emit("custom", 2));
  req.once("thrower", () => {
    throw new Error("thrown");
  });
  req.once("thrower", () => console.log("kept"));
  try {
    req.emit("thrower");
  } catch (error: any) {
    console.log(error.message, req.listenerCount("thrower"));
  }
  console.log(req.emit("thrower"));
  console.log(req.emit("response", "r1"), req.emit("response", "r2"));
}
{
  // The head goes out before the socket exists; the body comes with `end()`.
  class Slow extends http.Agent {
    createConnection(options: any, callback: any): any {
      setTimeout(() => {
        callback(null, net.connect(options.port, options.host));
      }, 5);
    }
  }
  const req = http.request({
    host: "127.0.0.1",
    port,
    path: "/continue",
    agent: new Slow(),
    headers: { Expect: "100-continue", "Content-Length": 3 },
  });
  const answer = read(req);
  req.on("continue", () => {
    console.log("continue");
    req.end("abc");
  });
  req.flushHeaders();
  console.log(await answer);
}

server.closeAllConnections();
server.close();
