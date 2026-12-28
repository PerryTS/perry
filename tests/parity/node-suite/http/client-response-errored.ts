import http from "node:http";

// `errored` of a client response is null until the response fails.
const server = http.createServer((_, response) => {
  response.writeHead(200, { "content-length": 10 });
  response.write("abc");
  setTimeout(() => response.destroy(), 30);
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const port = (server.address() as any).port;
await new Promise<void>((done) =>
  http.get({ port, host: "127.0.0.1" }, (response: any) => {
    console.log(response.errored, "errored" in response);
    response.on("error", (e: any) => console.log(e.code, response.errored === e));
    response.on("close", () => {
      console.log("close", response.errored?.code);
      done();
    });
    response.resume();
  }),
);
await new Promise<void>((done) =>
  http.get({ port, host: "127.0.0.1" }, (response: any) => {
    const reason = new Error("mine");
    response.on("error", (e: any) => console.log(e === reason));
    response.on("close", () => {
      console.log(response.errored === reason);
      done();
    });
    response.destroy(reason);
    console.log(response.errored === reason);
  }).on("error", () => {}),
);
server.close();
