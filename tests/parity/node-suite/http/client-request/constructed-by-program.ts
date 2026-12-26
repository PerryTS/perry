// `new http.ClientRequest()` takes the arguments of `http.request()`, and a
// subclass can override and call the methods of the request.
import http from "node:http";
import { once } from "node:events";

const server = http.createServer(async (req, res) => {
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
server.close();
