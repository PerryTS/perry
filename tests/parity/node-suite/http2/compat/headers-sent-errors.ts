// What a compat response refuses once its head is sent.
import http2 from "node:http2";

const attempt = (name: string, call: () => unknown) => {
  try {
    call();
    console.log(name, "ok");
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};
const server = http2.createServer((_request, response) => {
  response.writeHead(200, { a: "1" });
  response.write("x");
  attempt("writeHead", () => response.writeHead(200));
  attempt("setHeader", () => response.setHeader("a", "b"));
  attempt("removeHeader", () => response.removeHeader("a"));
  attempt("statusCode", () => {
    response.statusCode = 201;
  });
  attempt("appendHeader", () => (response as any).appendHeader("a", "b"));
  response.end("y");
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const session = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
const request = session.request();
request.resume();
await new Promise((resolve) => request.on("close", resolve));
session.close();
server.close();
