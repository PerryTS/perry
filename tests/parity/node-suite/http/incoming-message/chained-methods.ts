// The methods of a message that return it can be chained, on a client's
// response, on a server's request and on a server's response.
import http from "node:http";

const server = http.createServer((request, response) => {
  const events: string[] = [];
  request.pause().on("close", () => events.push("close"));
  request.setEncoding("utf8").setTimeout(5000).on("data", (chunk) => events.push(`${typeof chunk} ${chunk}`));
  request.resume().on("end", () => {
    events.push("end");
    console.log("request", events.join(), request.pause() === request, request.resume().url);
    response.setHeader("X-A", "1").appendHeader("X-B", "2").setHeaders(new Map([["X-C", "3"]]));
    response.setTimeout(5000).writeHead(200, { "X-D": "4" }).end("answer");
  });
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
const options = { port, host: "127.0.0.1", agent: false as const, method: "POST" };
const wait = (run: (done: () => void) => void) => new Promise<void>(run);

await wait((done) => {
  http.request(options, (r) => {
    r.resume().on("end", () => (console.log("resume", r.statusCode, r.headers["x-c"]), done()));
  }).end("body");
});
await wait((done) => {
  http.request(options, (r) => {
    r.pause().on("end", () => (console.log("pause"), done()));
    setTimeout(() => r.resume(), 5);
  }).end("body");
});
await wait((done) => {
  http.request(options, (r) => {
    let text = "";
    r.pause().setEncoding("utf8").resume().on("data", (chunk) => (text += chunk));
    r.on("end", () => (console.log("three", text), done()));
  }).end("body");
});
await wait((done) => {
  http.get(options, (r) => {
    console.log("itself", r.pause() === r, r.setEncoding("utf8") === r, r.setTimeout(5000) === r, r.resume() === r);
    console.log(typeof r.resume(), r.resume().statusMessage);
    r.setTimeout(5000).on("end", done);
  });
});
server.close();
