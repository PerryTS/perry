// The methods of a compat request and response that return them can be chained.
import http2 from "node:http2";

const server = http2.createServer((request, response) => {
  let text = "";
  request.setEncoding("utf8").on("data", (chunk) => (text += chunk));
  request.pause().resume().on("end", () => {
    console.log("request", text, request.resume() === request);
    response.writeHead(200, { "x-a": "1" }).end("answer");
  });
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
await new Promise<void>((done) => {
  const stream = client.request({ ":method": "POST" });
  let text = "";
  stream.on("response", (headers) => console.log(headers[":status"], headers["x-a"]));
  stream.on("data", (chunk) => (text += chunk));
  stream.on("end", () => (console.log(text), done()));
  stream.end("body");
});
client.close();
server.close();
