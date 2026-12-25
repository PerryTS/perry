// `request.destroy(error)`: the request emits that error, whatever it was doing.
import http from "node:http";

const server = http.createServer((q, r) => {
  if (q.url === "/open") r.write("one");
  else if (q.url === "/") r.end("hello");
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const mine = () => new Error("mine");
async function run(name: string, act: (request: any) => void, path = "/hang", end = true) {
  const events: string[] = [];
  const note = (event: string) => (error: any) => events.push(error ? `${event} ${error.message} ${error.code}` : event);
  const request = http.request({ port, host: "127.0.0.1", agent: false, path });
  for (const event of ["error", "close", "abort", "timeout"]) request.on(event, note(event));
  request.on("response", (response: any) => {
    for (const event of ["error", "close", "aborted", "end"]) response.on(event, note(`response ${event}`));
  });
  act(request);
  if (end) request.end();
  await wait(50);
  console.log(`${name}:`, events.join(", "), request.destroyed);
}
const later = (act: (request: any) => void) => (request: any) => setTimeout(() => act(request), 15);
await run("at once", (q) => q.destroy(mine()));
await run("at once, not ended", (q) => q.destroy(mine()), "/hang", false);
await run("at once, not ended, no error", (q) => q.destroy(), "/hang", false);
await run("later", later((q) => q.destroy(mine())));
await run("later, not ended", later((q) => q.destroy(mine())), "/hang", false);
await run("later, not ended, no error", later((q) => q.destroy()), "/hang", false);
await run("later, no error", later((q) => q.destroy()));
await run("later, null", later((q) => q.destroy(null)));
await run("timeout", (q) => q.setTimeout(15, () => q.destroy(mine())));
await run("twice", later((q) => (q.destroy(mine()), q.destroy(new Error("other")))));
await run("object", later((q) => q.destroy({ message: "object", code: "X" })));
await run("response under way", (q) => q.on("response", () => q.destroy(mine())), "/open");
await run("response under way, no error", (q) => q.on("response", () => q.destroy()), "/open");
await run("response read", (q) => q.on("response", (r: any) => r.resume().on("close", () => q.destroy(mine()))), "/");
await run("abort, response under way", (q) => q.on("response", () => q.abort()), "/open");
server.closeAllConnections();
server.close();
