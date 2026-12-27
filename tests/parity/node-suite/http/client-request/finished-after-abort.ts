// `finished()` of a request settles at `'abort'`, before its `'error'`.
import http from "node:http";
import { finished } from "node:stream";

const server = http.createServer((request) => {
  request.on("error", () => {});
  request.resume();
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as any).port;
for (const method of ["GET", "POST"]) {
  for (const how of ["abort", "destroy"] as const) {
    await new Promise<void>((resolve) => {
      const events: string[] = [];
      const request = http.request({ port, method, agent: false });
      request.on("error", (error: any) => events.push("error " + error.code));
      finished(request, (error: any) => events.push("finished " + error?.code));
      request.on("close", () => {
        console.log(method, how, events.join("; "));
        resolve();
      });
      if (method === "GET") request.end();
      else request.write("part");
      setTimeout(() => request[how](), 30);
    });
  }
}
server.closeAllConnections();
server.close();
