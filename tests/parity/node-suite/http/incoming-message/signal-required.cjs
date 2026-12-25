// `req.signal` when `http` is required, in a program that never names the
// class of its controller.
const http = require("http");

const server = http.createServer((request, response) => {
  console.log(typeof request.signal, request.signal.aborted);
  response.end("ok");
});
server.listen(0, "127.0.0.1", () => {
  http.get({ port: server.address().port, host: "127.0.0.1", agent: false }, (response) => {
    response.resume();
    response.on("end", () => server.close(() => console.log("closed")));
  });
});
