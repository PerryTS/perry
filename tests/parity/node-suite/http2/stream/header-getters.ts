import * as http2 from "node:http2";

// Every getter and trap of a header object answers once.
const make = () => {
  const reads: string[] = [];
  const headers: any = {
    get "x-a"() { reads.push("a"); return "1"; },
    get "x-list"() { reads.push("list"); return ["one", "two"]; },
    get "x-b"() { reads.push("b"); return { toString() { reads.push("text"); return "B"; } }; },
    get "x-c"() { reads.push("c"); return 3; },
  };
  return { headers, reads };
};
const server = http2.createServer();
server.on("stream", (stream: any) => {
  const info = make();
  Object.defineProperty(info.headers, ":status", { get() { info.reads.push("status"); return 103; }, enumerable: true });
  stream.additionalHeaders(info.headers);
  console.log("additionalHeaders", info.reads.join());
  const head = make();
  head.headers[Symbol.for("x")] = 1;
  stream.respond(new Proxy(head.headers, {
    ownKeys(target) { head.reads.push("keys"); return Reflect.ownKeys(target); },
    get(target, key, self) { head.reads.push("get"); return Reflect.get(target, key, self); },
  }), { waitForTrailers: true });
  console.log("respond", head.reads.join());
  console.log(Object.keys(stream.sentHeaders).join(), Object.getOwnPropertySymbols(stream.sentHeaders).length);
  stream.on("wantTrailers", () => {
    const trailers = make();
    stream.sendTrailers(trailers.headers);
    console.log("sendTrailers", trailers.reads.join());
  });
  stream.end("body");
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
const head = make();
const request: any = client.request(head.headers);
console.log("request", head.reads.join());
request.on("trailers", (headers: any) => console.log("trailers", headers["x-list"], headers["x-b"]));
request.on("close", () => { client.close(); server.close(); });
request.resume();
