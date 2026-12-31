import * as http2 from "node:http2";

// Trailers of a request, which its server reads.
const log = (...parts: any[]) => console.log(...parts);
const plain = (o: any) => JSON.stringify(o);
const trap = (name: string, run: () => any) => {
  try { log(name, run()); } catch (error: any) { log(name, error.name, error.code, error.message); }
};
const server = http2.createServer();
server.on("stream", (stream: any, headers: any) => {
  const own: string[] = [];
  stream.setEncoding("utf8");
  let data = "";
  stream.on("data", (text: string) => data += text);
  stream.on("trailers", (headers: any, flags: number) => own.push("  s data " + data, "  s trailers " + plain(headers) + " " + flags));
  stream.on("end", () => { own.push("  s end " + data); for (const line of own) log(line); stream.respond({}); stream.end("ok"); });
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
for (const [name, method, options, listen] of [
  ["pending", "POST", { waitForTrailers: true }, true], ["open", "POST", { waitForTrailers: true }, true], ["unheard", "POST", { waitForTrailers: true }, false],
  ["get", "GET", { waitForTrailers: true }, true], ["get open", "GET", { waitForTrailers: true, endStream: false }, true], ["without", "POST", {}, true],
] as any) {
  log(name);
  await new Promise<void>((resolve) => {
    const request: any = client.request({ ":method": method }, options);
    if (listen) request.on("wantTrailers", () => {
      log("  c wantTrailers", request.writableFinished);
      trap("  c sendTrailers", () => request.sendTrailers({ "x-t": "1" }));
      log("  c sentTrailers", plain(request.sentTrailers));
    });
    trap("  c early", () => request.sendTrailers({ "x-t": "0" }));
    request.on("finish", () => log("  c finish"));
    request.on("error", (error: any) => log("  c error", error.code, error.message));
    request.on("close", () => (log("  c close", request.rstCode), setTimeout(resolve, 20)));
    request.resume();
    if (!request.writableEnded) { request.write("a"); request.end("b"); }
  });
}
// A getter that throws opens no stream, so the session can close.
trap("getter", () => client.request({}, { get waitForTrailers() { throw new Error("getter"); } } as any));
client.on("close", () => log("client close"));
client.close();
server.close();
