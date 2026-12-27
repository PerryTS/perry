// `new http.ClientRequest()` takes the arguments of `http.request()`, and a
// subclass can override and call the methods of the request.
import http from "node:http";
import { once } from "node:events";

const server = http.createServer(async (req, res) => {
  if (req.url === "/lost") return req.socket.destroy();
  let body = "";
  for await (const chunk of req) body += chunk;
  res.end(`${req.method} ${req.url} ${req.headers["x-a"]} [${body}]`);
});
await once(server.listen(0, "127.0.0.1"), "listening");
const port = (server.address() as any).port;
const base = `http://127.0.0.1:${port}`;

const answer = async (name: string, start: (done: (res: any) => void) => any, body?: string) => {
  const text = await new Promise<string>((resolve) => {
    start((res) => {
      let body = "";
      res.on("data", (chunk: any) => { body += chunk; });
      res.on("end", () => resolve(body));
    }).end(body);
  });
  console.log(name, "->", text);
};

await answer("url, callback", (done) => new http.ClientRequest(base + "/a", done));
await answer("URL, callback", (done) => new http.ClientRequest(new URL(base + "/b"), done));
await answer("options, callback", (done) =>
  new http.ClientRequest({ port, host: "127.0.0.1", path: "/c", method: "POST", headers: { "x-a": "1" } } as any, done), "w");
await answer("url, options, callback", (done) =>
  new (http.ClientRequest as any)(base + "/d", { method: "PUT" }, done), "w");

class Upper extends http.ClientRequest {
  seen: string[] = [];
  constructor(options: any, callback?: any) {
    super(options, callback);
    this.on("socket", () => this.seen.push("socket"));
    this.once("finish", () => this.seen.push("finish"));
  }
  write(chunk: any, ...rest: any[]): any {
    this.seen.push("write");
    return (super.write as any)(String(chunk).toUpperCase(), ...rest);
  }
}
const options = { port, host: "127.0.0.1", path: "/s", method: "POST" };
let request: any;
await answer("subclass", (done) => {
  request = new Upper(options, done);
  request.setHeader("x-a", "2");
  request.write("abc");
  return request;
}, "w");
console.log(request instanceof Upper, request instanceof http.ClientRequest, request.seen.join());

const heard: any = new Upper(options);
const listener = () => {};
heard.on("response", listener);
heard.prependListener("response", listener);
console.log(heard.listenerCount("response"), heard.listeners("response").length);
heard.off("response", listener);
heard.removeAllListeners("response");
console.log(heard.listenerCount("response"), heard.emit("mine"));
heard.on("mine", (value: any) => console.log("mine", value));
console.log(heard.emit("mine", 2));
const response = once(heard, "response");
heard.end();
(await response)[0].resume();
await once(heard, "close");
console.log(heard.destroyed, heard.seen.join());

// Every way to make a request gives the same state at each step.
class Request extends http.ClientRequest {}
const kinds: [string, (options: any) => any][] = [
  ["request()", (options) => http.request(options)],
  ["ClientRequest", (options) => new http.ClientRequest(options)],
  ["subclass", (options) => new Request(options)],
];
const fields = [
  "headersSent", "writableEnded", "writableFinished", "writableLength", "writableHighWaterMark",
  "writableObjectMode", "writableNeedDrain", "writableCorked", "writable", "closed", "errored",
  "destroyed", "finished", "aborted", "reusedSocket", "path", "method", "host", "protocol",
  "maxHeadersCount", "_header",
];
const show = (name: string, step: string, request: any) => {
  console.log(name, step, fields.map((field) => `${field}=${String(request[field]).split("\r\n")[0]}`).join());
  console.log(typeof request.agent, request.closed, request.writable, request.headersSent, request.errored);
};
const closing = (request: any) => new Promise<void>((done) => request.on("close", () => done()));
for (const [name, make] of kinds) {
  const start = () => make({ ...options, agent: false }).on("error", () => {});

  const answered = start();
  show(name, "made", answered);
  answered.cork();
  answered.write("a");
  show(name, "corked", answered);
  answered.uncork();
  answered.end("b");
  show(name, "ended", answered);
  const [response] = await once(answered, "response");
  show(name, "answered", answered);
  console.log(answered.socket === response.socket, answered.connection === response.socket);
  response.resume();
  await closing(answered);
  show(name, "closed", answered);

  for (const [step, stop] of [
    ["destroyed", (request: any) => request.destroy()],
    ["destroyed with an error", (request: any) => request.destroy(new Error("mine"))],
    ["aborted", (request: any) => request.abort()],
  ] as const) {
    const stopped = start();
    stop(stopped);
    show(name, step, stopped);
    await closing(stopped);
    show(name, `${step}, closed`, stopped);
  }

  const failed = make({ ...options, agent: false, path: "/lost" });
  const closed = closing(failed);
  await new Promise<void>((done) => failed.on("error", () => { show(name, "error", failed); done(); }).end());
  await closed;
  show(name, "error, closed", failed);
}
server.close();
