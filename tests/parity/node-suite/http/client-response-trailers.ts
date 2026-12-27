// The trailers of a client response keep their order, and `rawTrailers` their
// names as they came.
import http from "node:http";

const server = http.createServer((request, response) => {
  request.resume();
  response.writeHead(200, { Trailer: "X-Second, x-first" });
  response.write("body");
  response.addTrailers({ "X-Second": "1", "x-first": "2" });
  response.end();
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as any).port;
await new Promise<void>((resolve) => {
  http.get({ port, agent: false }, (response: any) => {
    const show = (when: string) => console.log(when, JSON.stringify([response.rawTrailers, response.trailers]));
    show("early");
    response.resume();
    response.on("end", () => {
      show("end");
      console.log(JSON.stringify(response.trailersDistinct));
      resolve();
    });
  });
});
server.close();
