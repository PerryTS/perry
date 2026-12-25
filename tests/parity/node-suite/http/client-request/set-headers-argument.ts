// `setHeaders()` names the value it refuses, on a request and on a response.
import http from "node:http";

const refuse = (name: string, message: any) => {
  for (const value of [null, {}, [], "x", 1, undefined]) {
    try {
      message.setHeaders(value);
    } catch (error: any) {
      console.log(name, error.code, error.message);
    }
  }
};
const server = http.createServer((_, response) => {
  refuse("response", response);
  response.end();
});
server.listen(0, "127.0.0.1", () => {
  const request = http.request({ port: (server.address() as any).port, agent: false }, (response) => {
    response.resume();
    response.on("end", () => server.close());
  });
  refuse("request", request);
  request.end();
});
