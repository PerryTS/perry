import http from "node:http";
import net from "node:net";

// A request that never ends times out also when its response is out already,
// and 'clientError' hears of it.
async function run(label: string, handler: http.RequestListener, onClientError?: (s: any) => void) {
  const seen: string[] = [];
  const server = http.createServer(
    { requestTimeout: 300, headersTimeout: 200, connectionsCheckingInterval: 50 } as any,
    (request, response) => {
      request.on("error", (e: any) => seen.push(`request ${e.code}`));
      request.resume();
      handler(request, response);
    },
  );
  if (onClientError) {
    server.on("clientError", (e: any, socket: any) => {
      seen.push(`clientError ${e.code}`);
      onClientError(socket);
    });
  }
  server.on("connection", (s) => s.on("error", () => {}));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const client = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  let got = "";
  client.on("data", (chunk) => (got += chunk));
  client.on("error", () => {});
  client.write("POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 6\r\n\r\nabc");
  await new Promise<void>((done) => client.on("close", () => done()));
  // Both sides have closed by then.
  await new Promise((done) => setTimeout(done, 30));
  console.log(label, seen.join(" | "), JSON.stringify(got.match(/HTTP\/1.1 \d+/g)));
  server.close();
}
await run("ended", (_, r) => r.end("x"), (s) => s.destroy());
await run("started", (_, r) => r.write("x"), (s) => s.destroy());
await run("unanswered", () => {}, (s) => s.destroy());
await run("unanswered, no listener", () => {});
await run("started, no listener", (_, r) => r.write("x"));
