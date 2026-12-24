// The Host of a CONNECT is its `path`, and an Agent of the program sees that
// path in the request and in the options.
import http from "node:http";

const server = http.createServer();
server.on("connect", (request, socket) => {
  console.log("  Host", request.headers.host!.replace(String(port), "PORT"));
  socket.end("HTTP/1.1 200 OK\r\n\r\n");
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
class Agent extends http.Agent {
  addRequest(request: any, options: any, ...rest: any[]) {
    console.log("  addRequest", request.path, options.path, request.method);
    return (http.Agent.prototype as any).addRequest.call(this, request, options, ...rest);
  }
}
const connect = (name: string, ...args: any[]) =>
  new Promise<void>((done) => {
    const request = (http.request as any)(...args);
    request.on("connect", (response: any, socket: any) => {
      console.log(name, response.statusCode, request.path);
      socket.destroy();
      done();
    });
    request.on("error", (error: any) => (console.log(name, error.code), done()));
    request.end();
  });
const base = { host: "127.0.0.1", port, method: "CONNECT", agent: false };
await connect("authority", { ...base, path: "a:1" });
await connect("a path", { ...base, path: "/a" });
await connect("none", base);
await connect("own Host", { ...base, path: "a:1", headers: { Host: "h" } });
await connect("Agent", { ...base, path: "a:1", agent: new Agent() });
await connect("URL and Agent", `http://127.0.0.1:${port}`, { method: "CONNECT", path: "b:2", agent: new Agent() });
server.close();
