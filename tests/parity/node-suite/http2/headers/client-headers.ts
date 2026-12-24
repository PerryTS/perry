// The headers of both sides as their programs see them.
import * as http2 from "node:http2";

const keys = (headers: object) => Object.keys(headers).join();
const server = http2.createServer();
server.on("stream", (stream, headers, _flags, raw: any) => {
  console.log("server", keys(headers));
  console.log("x-many", headers["x-many"], "x-n", headers["x-n"], "cookie", headers.cookie);
  console.log("raw", raw.filter((_: string, i: number) => i % 2 === 0).join());
  stream.respond({ ":status": 201, "set-cookie": ["a=1", "b=2"], "x-n": 5, "x-many": ["1", "2"], "X-Case": "Kept" });
  const sent = stream.sentHeaders as any;
  console.log("sent", keys(sent), sent[":status"], sent["set-cookie"], typeof sent["x-n"], typeof sent.date);
  if (headers[":method"] !== "HEAD") stream.end("ok");
});

server.listen(0, "127.0.0.1", async () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  const request = (headers: any) => new Promise<void>((resolve) => {
    const req = client.request(headers);
    req.on("response", (got, flags) => {
      console.log("client", keys(got), got[":status"], got["set-cookie"], got["x-n"], got["x-many"], got["x-case"], flags);
    });
    const sent = req.sentHeaders as any;
    console.log("request sent", sent && keys(sent), Array.isArray(sent?.["x-many"]));
    req.resume();
    req.on("close", resolve);
  });
  await request({ "x-b": "2", ":path": "/", "X-Many": ["1", "2"], "x-n": 7, cookie: ["c=1", "d=2"], "x-a": "1", "x-none": undefined });
  await request({ ":method": "HEAD", ":path": "/head" });
  for (const bad of [
    { connection: "close" }, { "bad name": "1" }, { "content-type": ["a", "b"] },
    { ":method": "CONNECT" }, { ":method": "CONNECT", ":authority": "a:1", ":path": "/" },
  ] as any[]) {
    try { client.request(bad); console.log("no error"); } catch (error: any) { console.log(error.name, error.code, error.message); }
  }
  client.close();
  server.close();
});
