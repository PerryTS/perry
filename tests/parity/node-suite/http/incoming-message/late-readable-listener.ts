// A 'readable' listener added after a request without a body ended still hears
// it, and then its 'end'.
import http from "node:http";

const server = http.createServer((request, response) => {
  request.on("end", () => (console.log("end"), response.end("answer")));
  setTimeout(() => request.on("readable", () => console.log("readable", request.read())), 20);
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
for (const method of ["GET", "POST"])
  await new Promise<void>((done) => {
    const request = http.request({ port, host: "127.0.0.1", agent: false, method }, (response) => {
      response.on("data", (chunk) => console.log(method, String(chunk)));
      response.on("end", done);
    });
    request.end();
  });
server.close();
